//! What the user adds to exported rows, and leaves out of them.

use serde::{Deserialize, Serialize};

use crate::{
    Column, ColumnInfo, DbError, Engine, ErrorKind, Flow, Result, Sink, Value, ValueKind, clickhouse,
    copy_result::type_of,
    design::{definition, primary_key},
    edit::quote,
};

/// Each of them applies to the formats that it makes sense for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportOptions {
    pub column_names: bool,
    pub row_numbers: bool,
    /// Each column becomes a row.
    pub transposed: bool,
    /// `CREATE TABLE` in front of the first `INSERT`.
    pub definition: bool,
    pub skips_computed: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self { column_names: true, row_numbers: false, transposed: false, definition: false, skips_computed: false }
    }
}

/// What is known about the rows of an export.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Exported {
    /// That of the table, for `INSERT` statements and for the sheet of Excel.
    pub name: String,
    /// The table column behind each column of the rows, if it is known.
    pub columns: Vec<Option<ColumnInfo>>,
    pub options: ExportOptions,
}

impl From<&str> for Exported {
    fn from(name: &str) -> Self {
        Self { name: name.to_owned(), ..Self::default() }
    }
}

impl Exported {
    fn is_skipped(&self, column: Option<&ColumnInfo>) -> bool {
        self.options.skips_computed && column.is_some_and(|info| info.generated)
    }

    /// Whether the first line has names or numbers.
    pub(crate) fn has_header(&self) -> bool {
        if self.options.transposed { self.options.row_numbers } else { self.options.column_names }
    }

    /// The places of the columns that are exported, out of this many. Somebody can have changed the table since
    /// it was loaded, and then nobody knows which of them are computed.
    pub(crate) fn kept(&self, count: usize) -> Vec<usize> {
        let is_known = self.columns.len() == count;
        (0..count).filter(|&column| !is_known || !self.is_skipped(self.columns[column].as_ref())).collect()
    }

    /// The table for these rows. Its columns take every exported value, so none of them is computed.
    pub(crate) fn create(&self, engine: Engine, columns: &[Column]) -> String {
        let known: Vec<_> = self.columns.iter().filter(|column| !self.is_skipped(column.as_ref())).collect();
        let info = |(index, column): (usize, &Column)| {
            let known = known.get(index).filter(|_| known.len() == columns.len());
            match known.and_then(|info| info.as_ref()) {
                Some(info) => ColumnInfo {
                    name: column.name.clone(),
                    // The sequence that the default takes its numbers from may not be there.
                    default: info.default.clone().filter(|_| !info.generated && !info.is_numbered()),
                    // SQL Server refuses values for such a column.
                    identity: info.identity && engine != Engine::SqlServer,
                    ..info.clone()
                },
                None => ColumnInfo {
                    name: column.name.clone(),
                    type_name: type_of(engine, column),
                    ..ColumnInfo::default()
                },
            }
        };
        let infos: Vec<ColumnInfo> = columns.iter().enumerate().map(info).collect();
        let mut lines: Vec<String> = infos.iter().map(|info| definition(engine, info)).collect();
        let key = primary_key(&infos);
        let mut storage = String::new();
        if engine == Engine::ClickHouse {
            storage = clickhouse::storage(&key);
        } else if !key.is_empty() {
            let key: Vec<String> = key.iter().map(|name| quote(engine, name)).collect();
            lines.push(format!("PRIMARY KEY ({})", key.join(", ")));
        }
        let table = crate::complete::identifier(engine, &self.name);
        format!("CREATE TABLE {table} (\n    {}\n){storage};\n", lines.join(",\n    "))
    }
}

/// All rows have to be in memory before the first line can be written.
const MOST_TRANSPOSED: usize = 10_000;

/// Changes rows on their way to a format as the user wants them.
pub(crate) struct Shape {
    table: Exported,
    /// Whether the format shows the rows as a grid, which can also be turned.
    is_grid: bool,
    kept: Vec<usize>,
    /// Those that came in.
    pub(crate) rows: usize,
    /// The number of rows before the first one.
    pub(crate) offset: usize,
    waiting: Option<(Vec<Column>, Vec<Vec<Value>>)>,
}

fn plain(name: String, kind: ValueKind) -> Column {
    Column { name, type_name: String::new(), kind, origin: None }
}

impl Shape {
    pub(crate) fn new(table: Exported, is_grid: bool) -> Self {
        Self { table, is_grid, kept: Vec::new(), rows: 0, offset: 0, waiting: None }
    }

    pub(crate) fn begin(&mut self, columns: Vec<Column>, out: &mut impl Sink) -> Result<()> {
        self.finish(out)?;
        self.kept = self.table.kept(columns.len());
        let columns = self.kept.iter().map(|&column| columns[column].clone());
        if self.is_grid && self.table.options.transposed {
            self.waiting = Some((columns.collect(), Vec::new()));
            return Ok(());
        }
        let number = (self.is_grid && self.table.options.row_numbers).then(|| plain("#".into(), ValueKind::Number));
        out.begin(number.into_iter().chain(columns).collect())
    }

    pub(crate) fn row(&mut self, mut row: Vec<Value>, out: &mut impl Sink) -> Result<Flow> {
        self.rows += 1;
        if self.kept.len() < row.len() {
            row = self.kept.iter().map(|&column| std::mem::replace(&mut row[column], Value::Null)).collect();
        }
        if let Some((_, rows)) = &mut self.waiting {
            if rows.len() == MOST_TRANSPOSED {
                return Err(DbError::new(ErrorKind::Io, "Only up to 10,000 rows can be transposed"));
            }
            rows.push(row);
            return Ok(Flow::Continue);
        }
        if self.is_grid && self.table.options.row_numbers {
            row.insert(0, Value::Number((self.offset + self.rows).to_string()));
        }
        out.row(row)
    }

    /// Writes the rows that had to wait for the last one.
    pub(crate) fn finish(&mut self, out: &mut impl Sink) -> Result<()> {
        let Some((columns, mut rows)) = self.waiting.take() else { return Ok(()) };
        let has_names = self.table.options.column_names;
        let names = has_names.then(|| plain("#".into(), ValueKind::Text));
        let first = self.offset + self.rows - rows.len();
        let numbers = (1..=rows.len()).map(|number| plain((first + number).to_string(), ValueKind::Other));
        out.begin(names.into_iter().chain(numbers).collect())?;
        for (index, column) in columns.into_iter().enumerate() {
            let name = has_names.then_some(Value::Text(column.name));
            let values = rows.iter_mut().map(|row| std::mem::replace(&mut row[index], Value::Null));
            out.row(name.into_iter().chain(values).collect())?;
        }
        Ok(())
    }
}
