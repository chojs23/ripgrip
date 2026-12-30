//! Writes the rows of several tables into a folder, one file for each of them.

use std::{collections::HashSet, path::PathBuf};

use crate::{
    Column, ColumnInfo, CsvStyle, DbError, Engine, ErrorKind, Flow, Outcome, Result, Session, Sink, Table, Value,
    Window, edit,
    export::{FileExporter, FileFormat, Format},
    export_options::{ExportOptions, Exported},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TablesExport {
    pub schema: String,
    pub tables: Vec<Table>,
    pub format: FileFormat,
    pub options: ExportOptions,
    pub folder: PathBuf,
}

/// How many rows are written before the progress is told.
const STEP: usize = 1000;

impl TablesExport {
    /// The formats that fit all of the tables.
    pub fn formats(engine: Engine, own: &[CsvStyle], tables: &[Table]) -> Vec<FileFormat> {
        let mut all = tables.iter().map(|table| FileFormat::all_for(engine, own, &columns(table)));
        let first = all.next().unwrap_or_default();
        let labels: Vec<HashSet<String>> =
            all.map(|formats| formats.iter().map(|format| format.label().to_owned()).collect()).collect();
        first.into_iter().filter(|format| labels.iter().all(|known| known.contains(format.label()))).collect()
    }

    /// Where the rows of each table go.
    pub fn files(&self) -> Vec<PathBuf> {
        let mut taken = HashSet::new();
        let names = self.tables.iter().map(|table| {
            // Names of tables can have letters that those of files cannot, above all on Windows.
            let is_allowed = |letter: char| !letter.is_control() && !r#"/\:*?"<>|"#.contains(letter);
            let name: String = table.name.chars().map(|letter| if is_allowed(letter) { letter } else { '-' }).collect();
            let names = (1..).map(|number| if number == 1 { name.clone() } else { format!("{name} {number}") });
            // For most systems, `Orders.csv` and `orders.csv` are one file.
            let name =
                names.into_iter().find(|name| taken.insert(name.to_lowercase())).expect("there is no last number");
            self.folder.join(self.format.file_name(&name))
        });
        names.collect()
    }
}

fn columns(table: &Table) -> Vec<Option<ColumnInfo>> {
    table.columns.iter().cloned().map(Some).collect()
}

/// Counts the rows on their way into a file.
struct Counted<'a, P> {
    file: FileExporter,
    count: &'a mut usize,
    progress: &'a mut P,
}

impl<P: FnMut(usize) -> bool + Send> Sink for Counted<'_, P> {
    fn begin(&mut self, columns: Vec<Column>) -> Result<()> {
        self.file.begin(columns)
    }

    fn row(&mut self, row: Vec<Value>) -> Result<Flow> {
        *self.count += 1;
        if self.count.is_multiple_of(STEP) && !(self.progress)(*self.count) {
            return Err(DbError::new(ErrorKind::Cancelled, "Stopped."));
        }
        self.file.row(row)
    }
}

impl Session {
    /// Files that are complete stay, also if a later one fails. The count is that of the rows.
    pub async fn export_tables(
        &mut self,
        export: &TablesExport,
        mut progress: impl FnMut(usize) -> bool + Send,
    ) -> Result<Outcome> {
        let engine = self.engine();
        let (mut count, mut warnings) = (0, Vec::new());
        for (table, path) in export.tables.iter().zip(export.files()) {
            let format = match &export.format {
                FileFormat::Text(Format::SqlUpdates(_)) => FileFormat::Text(Format::SqlUpdates(columns(table).into())),
                format => format.clone(),
            };
            let exported = Exported { name: table.name.clone(), columns: columns(table), options: export.options };
            let query = edit::table_query(engine, &export.schema, &table.name, "", "");
            let written = async {
                let file = FileExporter::create(&path, format, engine, exported)?;
                let mut counted = Counted { file, count: &mut count, progress: &mut progress };
                self.run(&query, Window::ALL, &mut counted).await?;
                counted.file.finish()
            };
            let outcome = written.await.map_err(|error| match error.kind {
                ErrorKind::Cancelled => error,
                _ => {
                    let message = format!("{} was not exported: {}", table.name, error.message);
                    DbError { message, position: None, ..error }
                }
            })?;
            warnings.extend(outcome.warning.map(|warning| format!("In {}: {warning}", table.name)));
            if !progress(count) {
                return Err(DbError::new(ErrorKind::Cancelled, "Stopped."));
            }
        }
        Ok(Outcome { count, warning: (!warnings.is_empty()).then(|| warnings.join("\n")) })
    }
}
