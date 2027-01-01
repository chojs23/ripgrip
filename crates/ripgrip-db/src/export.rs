//! Writes query results in other formats, for files and the clipboard.

use std::{
    collections::HashSet,
    fs::File,
    io::{self, BufWriter, Write},
    path::Path,
    sync::Arc,
};

use crate::{
    Column, ColumnInfo, CsvStyle, Engine, Flow, Outcome, Result, ResultSet, Sink, Value, ValueKind,
    complete::identifier,
    document::Node,
    edit,
    excel::ExcelWriter,
    export_options::{Exported, Shape},
    import::{BATCH_BYTES, BATCH_ROWS},
    markup,
    session::mongodb::types::to_json,
    text_file::{Charset, LineBreak, TextFormat},
    unfinished::Unfinished,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Format {
    Csv,
    Tsv,
    /// Made by the user.
    Own(Arc<CsvStyle>),
    Json,
    SqlInserts,
    /// Many rows in each statement.
    SqlLongInserts,
    /// Has the table column behind each column of the rows.
    SqlUpdates(Arc<[Option<ColumnInfo>]>),
    Markdown,
    Html,
    Xml,
}

impl Format {
    /// `own` are the styles of the user. `table` has the table column behind each column of the rows, if all rows
    /// are from one table and have its whole key.
    pub fn all_for(engine: Engine, own: &[CsvStyle], table: &[Option<ColumnInfo>]) -> Vec<Format> {
        let own = own.iter().map(|style| Format::Own(Arc::new(style.clone())));
        let has_key = table.iter().flatten().any(|column| column.primary_key);
        let updates = has_key && table.iter().flatten().any(can_be_set);
        let sql = [Format::SqlInserts, Format::SqlLongInserts].into_iter();
        let sql = sql.chain(updates.then(|| Format::SqlUpdates(table.into())));
        let sql = sql.filter(|_| engine.is_relational());
        let texts = [Format::Markdown, Format::Html, Format::Xml];
        [Format::Csv, Format::Tsv].into_iter().chain(own).chain([Format::Json]).chain(sql).chain(texts).collect()
    }

    pub fn label(&self) -> &str {
        match self {
            Format::Csv => "CSV",
            Format::Tsv => "TSV",
            Format::Own(style) => &style.name,
            Format::Json => "JSON",
            Format::SqlInserts => "SQL Inserts",
            Format::SqlLongInserts => "SQL Inserts (Multi-Row)",
            Format::SqlUpdates(_) => "SQL Updates",
            Format::Markdown => "Markdown",
            Format::Html => "HTML",
            Format::Xml => "XML",
        }
    }

    /// Whether each column of the rows has to be one of the table that takes them.
    pub fn is_insert(&self) -> bool {
        matches!(self, Format::SqlInserts | Format::SqlLongInserts)
    }

    /// An `UPDATE` never has computed columns, and knows the others by their places.
    fn fit(&self, mut table: Exported) -> Exported {
        table.options.skips_computed &= !matches!(self, Format::SqlUpdates(_));
        table
    }

    /// Whether the rows are a grid of cells, and not values with a name each.
    pub fn is_grid(&self) -> bool {
        matches!(self, Format::Csv | Format::Tsv | Format::Own(_) | Format::Markdown | Format::Html)
    }

    fn extension(&self) -> &'static str {
        match self {
            Format::Own(style) if style.delimiter == '\t' => "tsv",
            Format::Csv | Format::Own(_) => "csv",
            Format::Tsv => "tsv",
            Format::Json => "json",
            Format::SqlInserts | Format::SqlLongInserts | Format::SqlUpdates(_) => "sql",
            Format::Markdown => "md",
            Format::Html => "html",
            Format::Xml => "xml",
        }
    }

    /// `None` for those without separated values.
    fn style(&self) -> Option<Arc<CsvStyle>> {
        match self {
            Format::Csv => Some(Arc::default()),
            Format::Tsv => Some(Arc::new(CsvStyle::tabs())),
            Format::Own(style) => Some(style.clone()),
            _ => None,
        }
    }
}

fn can_be_set(column: &ColumnInfo) -> bool {
    !column.primary_key && !column.generated && !column.identity
}

/// Excel is not a text, so it only goes into a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileFormat {
    Text(Format),
    Excel,
}

impl FileFormat {
    pub fn all_for(engine: Engine, own: &[CsvStyle], table: &[Option<ColumnInfo>]) -> Vec<FileFormat> {
        let texts = Format::all_for(engine, own, table).into_iter();
        let mut formats: Vec<FileFormat> = texts.map(FileFormat::Text).collect();
        formats.insert(own.len() + 2, FileFormat::Excel);
        formats
    }

    pub fn label(&self) -> &str {
        match self {
            FileFormat::Text(format) => format.label(),
            FileFormat::Excel => "Excel",
        }
    }

    pub fn is_insert(&self) -> bool {
        matches!(self, FileFormat::Text(format) if format.is_insert())
    }

    pub fn is_grid(&self) -> bool {
        match self {
            FileFormat::Text(format) => format.is_grid(),
            FileFormat::Excel => true,
        }
    }

    pub fn file_name(&self, title: &str) -> String {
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
    shape: Shape,
    file: Unfinished,
}

enum Out {
    Text(Box<Text<BufWriter<File>>>),
    Excel(Box<ExcelWriter>),
}

impl FileExporter {
    pub fn create(path: &Path, format: FileFormat, engine: Engine, table: impl Into<Exported>) -> Result<Self> {
        let table = match &format {
            FileFormat::Text(format) => format.fit(table.into()),
            FileFormat::Excel => table.into(),
        };
        let shape = Shape::new(table.clone(), format.is_grid());
        let file = Unfinished::new(path)?;
        let out = BufWriter::new(File::create(file.part())?);
        let out = match format {
            FileFormat::Text(format) => {
                Out::Text(Box::new(Text { is_file: true, ..Text::new(out, format, engine, table) }))
            }
            FileFormat::Excel => Out::Excel(Box::new(ExcelWriter::new(out, &table.name, table.has_header())?)),
        };
        Ok(Self { out, shape, file })
    }

    pub fn finish(mut self) -> Result<Outcome> {
        self.shape.finish(&mut self.out)?;
        let warning = match self.out {
            Out::Text(text) => {
                text.finish()?;
                None
            }
            Out::Excel(writer) => writer.finish()?,
        };
        self.file.keep()?;
        Ok(Outcome { count: self.shape.rows, warning })
    }
}

impl Sink for Out {
    fn begin(&mut self, columns: Vec<Column>) -> Result<()> {
        match self {
            Out::Text(text) => text.begin(columns),
            Out::Excel(writer) => writer.begin(columns),
        }
    }

    fn row(&mut self, row: Vec<Value>) -> Result<Flow> {
        match self {
            Out::Text(text) => text.row(row),
            Out::Excel(writer) => writer.row(row),
        }
    }
}

impl Sink for FileExporter {
    fn begin(&mut self, columns: Vec<Column>) -> Result<()> {
        self.shape.begin(columns, &mut self.out)
    }

    fn row(&mut self, row: Vec<Value>) -> Result<Flow> {
        self.shape.row(row, &mut self.out)
    }
}

/// Writes rows as they arrive, so exporting a large table needs little memory.
pub struct Exporter<W> {
    text: Text<W>,
    shape: Shape,
}

impl<W: Write + Send> Exporter<W> {
    pub fn new(out: W, format: Format, engine: Engine, table: impl Into<Exported>) -> Self {
        let table = format.fit(table.into());
        Self { shape: Shape::new(table.clone(), format.is_grid()), text: Text::new(out, format, engine, table) }
    }

    pub fn finish(mut self) -> Result<(W, usize)> {
        self.shape.finish(&mut self.text)?;
        Ok((self.text.finish()?, self.shape.rows))
    }
}

impl<W: Write + Send> Sink for Exporter<W> {
    fn begin(&mut self, columns: Vec<Column>) -> Result<()> {
        self.shape.begin(columns, &mut self.text)
    }

    fn row(&mut self, row: Vec<Value>) -> Result<Flow> {
        self.shape.row(row, &mut self.text)
    }
}

/// Writes rows that have their shape already.
struct Text<W> {
    out: W,
    format: Format,
    style: Option<Arc<CsvStyle>>,
    engine: Engine,
    table: Exported,
    /// Whether this has all that a file needs, and not only the rows.
    is_file: bool,
    /// The cells whose text is SQL and no value, as row and column.
    sql: HashSet<(usize, usize)>,
    columns: Vec<Column>,
    rows: usize,
    /// The rows and bytes in a statement that has not ended yet.
    batch: (usize, usize),
}

impl<W: Write> Text<W> {
    fn new(out: W, format: Format, engine: Engine, table: Exported) -> Self {
        let (style, sql) = (format.style(), HashSet::new());
        Self { out, format, style, engine, table, is_file: false, sql, columns: Vec::new(), rows: 0, batch: (0, 0) }
    }

    fn finish(mut self) -> Result<W> {
        match self.format {
            Format::Json => self.out.write_all(if self.rows == 0 { b"[]\n" } else { b"\n]\n" })?,
            Format::Html => {
                markup::html_end(&mut self.out)?;
                if self.is_file {
                    markup::page_end(&mut self.out)?;
                }
            }
            Format::Xml => markup::xml_end(&mut self.out)?,
            Format::SqlLongInserts => self.end_statement()?,
            _ => {}
        }
        self.out.flush()?;
        Ok(self.out)
    }

    fn write_row(&mut self, row: &[Value]) -> Result<()> {
        if let Some(style) = self.style.clone() {
            return self.delimited(&style, row.iter().map(Value::display));
        }
        match &self.format {
            Format::Csv | Format::Tsv | Format::Own(_) => {}
            Format::Json => {
                self.out.write_all(if self.rows == 0 { b"[\n  {" } else { b",\n  {" })?;
                let is_mongo = self.engine == Engine::MongoDb;
                // Most documents do not have all fields, and would get them on their way back.
                let cells = self.columns.iter().zip(row).filter(|(_, value)| !is_mongo || **value != Value::Null);
                for (index, (column, value)) in cells.enumerate() {
                    if index > 0 {
                        self.out.write_all(b",")?;
                    }
                    serde_json::to_writer(&mut self.out, &column.name)?;
                    self.out.write_all(b":")?;
                    match is_mongo.then(|| to_json(column, value)).flatten() {
                        Some(json) => self.out.write_all(json.as_bytes())?,
                        None => write_json(&mut self.out, column.kind, value)?,
                    }
                }
                self.out.write_all(b"}")?;
            }
            Format::SqlInserts => {
                let values = self.columns.iter().map(|column| column.name.as_str()).zip(self.literals(row));
                let table = identifier(self.engine, &self.table.name);
                writeln!(self.out, "{};", edit::insert(self.engine, &table, values, false))?;
            }
            Format::SqlLongInserts => {
                let values = self.literals(row).join(", ");
                if self.batch.0 == 0 {
                    let names = self.columns.iter().map(|column| edit::quote(self.engine, &column.name));
                    let (table, names) =
                        (identifier(self.engine, &self.table.name), names.collect::<Vec<_>>().join(", "));
                    write!(self.out, "INSERT INTO {table} ({names}) VALUES\n({values})")?;
                } else {
                    write!(self.out, ",\n({values})")?;
                }
                self.batch = (self.batch.0 + 1, self.batch.1 + values.len());
                // Before version 23, Oracle takes one row at a time.
                let most = if self.engine == Engine::Oracle { 1 } else { BATCH_ROWS };
                if self.batch.0 == most || self.batch.1 >= BATCH_BYTES {
                    self.end_statement()?;
                }
            }
            Format::SqlUpdates(table) => {
                let (mut set, mut key) = (Vec::new(), Vec::new());
                for ((info, literal), (column, value)) in
                    table.iter().zip(self.literals(row)).zip(self.columns.iter().zip(row))
                {
                    match info {
                        Some(info) if info.primary_key => {
                            key.push(edit::compare(self.engine, &info.name, &column.type_name, "=", value));
                        }
                        Some(info) if can_be_set(info) => {
                            set.push(format!("{} = {literal}", edit::quote(self.engine, &info.name)));
                        }
                        _ => {}
                    }
                }
                let table = identifier(self.engine, &self.table.name);
                writeln!(self.out, "UPDATE {table} SET {} WHERE {};", set.join(", "), key.join(" AND "))?;
            }
            Format::Markdown => {
                let cells: Vec<String> = row.iter().map(|v| v.display().unwrap_or_default()).collect();
                self.markdown(&cells)?;
            }
            Format::Html => markup::html_row(&mut self.out, &self.columns, row)?,
            Format::Xml => markup::xml_row(&mut self.out, &self.columns, row)?,
        }
        Ok(())
    }

    fn literals(&self, row: &[Value]) -> Vec<String> {
        let literals = row.iter().enumerate().map(|(column, value)| match value {
            Value::Text(sql) if self.sql.contains(&(self.rows, column)) => format!("({sql})"),
            value => edit::literal_of(self.engine, &self.columns[column].type_name, value),
        });
        literals.collect()
    }

    fn end_statement(&mut self) -> io::Result<()> {
        if self.batch.0 > 0 {
            self.batch = (0, 0);
            self.out.write_all(b";\n")?;
        }
        Ok(())
    }

    fn delimited(&mut self, style: &CsvStyle, cells: impl Iterator<Item = Option<String>>) -> Result<()> {
        let line = style.line(cells);
        // The clipboard has an encoding of its own.
        if !self.is_file || style.charset == Charset::UTF_8 {
            return Ok(self.out.write_all(line.as_bytes())?);
        }
        let charset = Charset { has_bom: false, ..style.charset };
        // The line has its end already.
        let format = TextFormat { charset, line_break: LineBreak::Lf };
        Ok(self.out.write_all(&format.encode(&line)?)?)
    }

    fn markdown(&mut self, cells: &[String]) -> io::Result<()> {
        let cells: Vec<String> = cells.iter().map(|c| c.replace('|', "\\|").replace('\n', "<br>")).collect();
        writeln!(self.out, "| {} |", cells.join(" | "))
    }
}

impl<W: Write + Send> Sink for Text<W> {
    fn begin(&mut self, columns: Vec<Column>) -> Result<()> {
        self.columns = columns;
        let has_header = self.table.has_header();
        let names: Vec<String> = self.columns.iter().map(|c| c.name.clone()).collect();
        if let Some(style) = self.style.clone() {
            if self.is_file && style.charset.has_bom {
                self.out.write_all(&TextFormat { charset: style.charset, line_break: LineBreak::Lf }.encode("")?)?;
            }
            if style.has_header && has_header {
                self.delimited(&style, names.into_iter().map(Some))?;
            }
            return Ok(());
        }
        match self.format {
            Format::Html => {
                if self.is_file {
                    markup::page_start(&mut self.out, &self.table.name)?;
                }
                markup::html_head(&mut self.out, has_header.then_some(&self.columns))?;
            }
            Format::Xml => markup::xml_start(&mut self.out)?,
            // It always has a line for the names.
            Format::Markdown => {
                self.markdown(&if has_header { names.clone() } else { vec![String::new(); names.len()] })?;
                writeln!(self.out, "|{}", " --- |".repeat(names.len()))?;
            }
            Format::Csv | Format::Tsv | Format::Own(_) | Format::Json => {}
            Format::SqlInserts | Format::SqlLongInserts if self.table.options.definition => {
                self.out.write_all(self.table.create(self.engine, &self.columns).as_bytes())?;
            }
            Format::SqlInserts | Format::SqlLongInserts | Format::SqlUpdates(_) => {}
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
pub fn save(
    result: &ResultSet,
    path: &Path,
    format: FileFormat,
    engine: Engine,
    table: impl Into<Exported>,
) -> Result<Outcome> {
    let mut exporter = FileExporter::create(path, format, engine, table)?;
    exporter.shape.offset = result.offset;
    write_loaded(result, &mut exporter)?;
    exporter.finish()
}

/// Exports rows that are already loaded, for the clipboard.
pub fn to_string(result: &ResultSet, format: Format, engine: Engine, table: impl Into<Exported>) -> Result<String> {
    to_string_with_sql(result, HashSet::new(), format, engine, table)
}

/// The same for rows with cells whose text is SQL and no value, given as row and column.
pub fn to_string_with_sql(
    result: &ResultSet,
    sql: HashSet<(usize, usize)>,
    format: Format,
    engine: Engine,
    table: impl Into<Exported>,
) -> Result<String> {
    let mut exporter = Exporter::new(Vec::new(), format, engine, table);
    exporter.shape.offset = result.offset;
    let kept = exporter.text.table.kept(result.columns.len());
    let place = |column| kept.iter().position(|kept| *kept == column);
    exporter.text.sql = sql.into_iter().filter_map(|(row, column)| Some((row, place(column)?))).collect();
    write_loaded(result, &mut exporter)?;
    let (bytes, _) = exporter.finish()?;
    Ok(String::from_utf8(bytes).expect("every format writes UTF-8"))
}

fn as_document(value: &Value) -> Option<Node> {
    if let Value::Document(text) = value { Node::parse(text) } else { None }
}

/// A cell as JSON.
pub fn as_json(kind: ValueKind, value: &Value) -> String {
    let mut out = Vec::new();
    write_json(&mut out, kind, value).expect("nothing goes wrong in memory");
    String::from_utf8(out).expect("JSON is UTF-8")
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
