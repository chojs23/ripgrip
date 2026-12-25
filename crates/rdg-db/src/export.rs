//! Writes query results in other formats, for files and the clipboard.

use std::{
    fs::File,
    io::{self, BufWriter, Write},
    path::Path,
};

use crate::{
    Column, Engine, Flow, Outcome, Result, ResultSet, Sink, Value, ValueKind, complete::identifier, document::Node,
    edit, excel::ExcelWriter, unfinished::Unfinished,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Csv,
    Tsv,
    Json,
    SqlInserts,
    Markdown,
}

impl Format {
    const ALL: [Format; 5] = [Format::Csv, Format::Tsv, Format::Json, Format::SqlInserts, Format::Markdown];

    pub fn all_for(engine: Engine) -> impl Iterator<Item = Format> {
        Format::ALL.into_iter().filter(move |format| engine.is_relational() || *format != Format::SqlInserts)
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Csv => "CSV",
            Format::Tsv => "TSV",
            Format::Json => "JSON",
            Format::SqlInserts => "SQL Inserts",
            Format::Markdown => "Markdown",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Format::Csv => "csv",
            Format::Tsv => "tsv",
            Format::Json => "json",
            Format::SqlInserts => "sql",
            Format::Markdown => "md",
        }
    }
}

/// Excel is not a text, so it only goes into a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileFormat {
    Text(Format),
    Excel,
}

impl FileFormat {
    const ALL: [FileFormat; 6] = [
        FileFormat::Text(Format::Csv),
        FileFormat::Text(Format::Tsv),
        FileFormat::Excel,
        FileFormat::Text(Format::Json),
        FileFormat::Text(Format::SqlInserts),
        FileFormat::Text(Format::Markdown),
    ];

    pub fn all_for(engine: Engine) -> impl Iterator<Item = FileFormat> {
        let sql = FileFormat::Text(Format::SqlInserts);
        FileFormat::ALL.into_iter().filter(move |format| engine.is_relational() || *format != sql)
    }

    pub fn label(self) -> &'static str {
        match self {
            FileFormat::Text(format) => format.label(),
            FileFormat::Excel => "Excel",
        }
    }

    pub fn file_name(self, title: &str) -> String {
        let extension = match self {
            FileFormat::Text(format) => format.extension(),
            FileFormat::Excel => "xlsx",
        };
        format!("{title}.{extension}")
    }
}

/// Writes rows into a file, which is only there once it is complete.
pub struct FileExporter {
    // This has to end first, as it closes the file.
    out: Out,
    file: Unfinished,
}

enum Out {
    Text(Exporter<BufWriter<File>>),
    Excel(Box<ExcelWriter>),
}

impl FileExporter {
    /// The name of the table is for `INSERT` statements and for the sheet.
    pub fn create(path: &Path, format: FileFormat, engine: Engine, table: &str) -> Result<Self> {
        let file = Unfinished::new(path);
        let out = BufWriter::new(File::create(file.part())?);
        let out = match format {
            FileFormat::Text(format) => Out::Text(Exporter::new(out, format, engine, identifier(engine, table))),
            FileFormat::Excel => Out::Excel(Box::new(ExcelWriter::new(out, table)?)),
        };
        Ok(Self { out, file })
    }

    pub fn finish(self) -> Result<Outcome> {
        let outcome = match self.out {
            Out::Text(exporter) => Outcome { count: exporter.finish()?.1, warning: None },
            Out::Excel(writer) => writer.finish()?,
        };
        self.file.keep()?;
        Ok(outcome)
    }
}

impl Sink for FileExporter {
    fn begin(&mut self, columns: Vec<Column>) -> Result<()> {
        match &mut self.out {
            Out::Text(exporter) => exporter.begin(columns),
            Out::Excel(writer) => writer.begin(columns),
        }
    }

    fn row(&mut self, row: Vec<Value>) -> Result<Flow> {
        match &mut self.out {
            Out::Text(exporter) => exporter.row(row),
            Out::Excel(writer) => writer.row(row),
        }
    }
}

/// Writes rows as they arrive, so exporting a large table needs little memory.
pub struct Exporter<W> {
    out: W,
    format: Format,
    engine: Engine,
    /// Quoted table name for `INSERT` statements.
    table: String,
    columns: Vec<Column>,
    pub rows: usize,
}

impl<W: Write> Exporter<W> {
    pub fn new(out: W, format: Format, engine: Engine, table: impl Into<String>) -> Self {
        Self { out, format, engine, table: table.into(), columns: Vec::new(), rows: 0 }
    }

    pub fn finish(mut self) -> Result<(W, usize)> {
        if self.format == Format::Json {
            self.out.write_all(if self.rows == 0 { b"[]\n" } else { b"\n]\n" })?;
        }
        self.out.flush()?;
        Ok((self.out, self.rows))
    }

    fn write_row(&mut self, row: &[Value]) -> io::Result<()> {
        match self.format {
            Format::Csv => self.delimited(row.iter().map(|v| v.display()), b','),
            Format::Tsv => self.delimited(row.iter().map(|v| v.display()), b'\t'),
            Format::Json => {
                self.out.write_all(if self.rows == 0 { b"[\n  {" } else { b",\n  {" })?;
                for (index, (column, value)) in self.columns.iter().zip(row).enumerate() {
                    if index > 0 {
                        self.out.write_all(b",")?;
                    }
                    serde_json::to_writer(&mut self.out, &column.name)?;
                    self.out.write_all(b":")?;
                    write_json(&mut self.out, column.kind, value)?;
                }
                self.out.write_all(b"}")?;
                Ok(())
            }
            Format::SqlInserts => {
                let values = row.iter().map(|value| edit::literal(self.engine, value));
                let values = self.columns.iter().map(|c| c.name.as_str()).zip(values);
                writeln!(self.out, "{};", edit::insert(self.engine, &self.table, values, false))
            }
            Format::Markdown => {
                let cells: Vec<String> = row.iter().map(|v| v.display().unwrap_or_default()).collect();
                self.markdown(&cells)
            }
        }
    }

    /// NULL becomes an empty field and an empty string becomes `""`, so the two
    /// stay different after a round trip.
    fn delimited(&mut self, cells: impl Iterator<Item = Option<String>>, separator: u8) -> io::Result<()> {
        for (index, cell) in cells.enumerate() {
            if index > 0 {
                self.out.write_all(&[separator])?;
            }
            let Some(cell) = cell else { continue };
            let quote = cell.is_empty() || cell.bytes().any(|b| b == separator || matches!(b, b'"' | b'\n' | b'\r'));
            if quote {
                write!(self.out, "\"{}\"", cell.replace('"', "\"\""))?;
            } else {
                self.out.write_all(cell.as_bytes())?;
            }
        }
        self.out.write_all(b"\n")
    }

    fn markdown(&mut self, cells: &[String]) -> io::Result<()> {
        let cells: Vec<String> = cells.iter().map(|c| c.replace('|', "\\|").replace('\n', "<br>")).collect();
        writeln!(self.out, "| {} |", cells.join(" | "))
    }
}

impl<W: Write + Send> Sink for Exporter<W> {
    fn begin(&mut self, columns: Vec<Column>) -> Result<()> {
        self.columns = columns;
        let names: Vec<String> = self.columns.iter().map(|c| c.name.clone()).collect();
        match self.format {
            Format::Csv => self.delimited(names.into_iter().map(Some), b',')?,
            Format::Tsv => self.delimited(names.into_iter().map(Some), b'\t')?,
            Format::Markdown => {
                self.markdown(&names)?;
                writeln!(self.out, "|{}", " --- |".repeat(names.len()))?;
            }
            Format::Json | Format::SqlInserts => {}
        }
        Ok(())
    }

    fn row(&mut self, row: Vec<Value>) -> Result<Flow> {
        self.write_row(&row)?;
        self.rows += 1;
        Ok(Flow::Continue)
    }
}

fn write_loaded(result: &ResultSet, out: &mut impl Sink) -> Result<()> {
    out.begin(result.columns.clone())?;
    result.rows.iter().try_for_each(|row| out.row(row.clone()).map(|_| ()))
}

/// Exports rows that are already loaded into a file.
pub fn save(result: &ResultSet, path: &Path, format: FileFormat, engine: Engine, table: &str) -> Result<Outcome> {
    let mut exporter = FileExporter::create(path, format, engine, table)?;
    write_loaded(result, &mut exporter)?;
    exporter.finish()
}

/// Exports rows that are already loaded, for the clipboard.
pub fn to_string(result: &ResultSet, format: Format, engine: Engine, table: &str) -> Result<String> {
    let mut exporter = Exporter::new(Vec::new(), format, engine, identifier(engine, table));
    write_loaded(result, &mut exporter)?;
    let (bytes, _) = exporter.finish()?;
    Ok(String::from_utf8(bytes).expect("every format writes UTF-8"))
}

fn as_document(value: &Value) -> Option<Node> {
    if let Value::Document(text) = value { Node::parse(text) } else { None }
}

/// Numbers and JSON documents keep the exact text of the database. Parsing them
/// first would round long decimals and turn `12.50` into `12.5`.
fn write_json(out: &mut impl Write, kind: ValueKind, value: &Value) -> io::Result<()> {
    if let Some(node) = as_document(value) {
        return out.write_all(node.to_json().as_bytes());
    }
    let literal = match value {
        Value::Null => Some("null"),
        Value::Number(text) => Some(&**text).filter(|t| serde_json::from_str::<serde_json::Number>(t).is_ok()),
        Value::Text(text) if matches!(kind, ValueKind::Bool | ValueKind::Json) => {
            Some(&**text).filter(|t| serde_json::from_str::<serde::de::IgnoredAny>(t).is_ok())
        }
        Value::Text(_) | Value::Bytes(_) | Value::Document(_) => None,
    };
    match literal {
        Some(literal) => out.write_all(literal.as_bytes()),
        None => Ok(serde_json::to_writer(out, &value.display())?),
    }
}
