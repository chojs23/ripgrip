//! Writes a schema into an SQL file that creates it again.
//!
//! The file names no schema, so it can be run in any. See [`crate::script`].

use std::{
    collections::HashSet,
    fs::File,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

use ripgrip_sql::{TokenKind, tokenize};

use crate::{
    Column, DbError, Engine, ErrorKind, Flow, Outcome, Result, Session, Sink, Table, TableKind, Value, Window,
    catalog::text,
    complete::identifier,
    edit::{literal, literal_of, overriding},
    floats::{Floats, exactly},
    import::{BATCH_BYTES, BATCH_ROWS, rows_together},
    structure::{Kind, Object, PartKind, Structure, name_inside, needs},
    unfinished::Unfinished,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dump {
    pub schema: String,
    /// Only these tables, with the types, sequences and routines that they need. All objects if there are none.
    pub tables: Vec<String>,
    pub with_structure: bool,
    pub with_rows: bool,
    pub path: PathBuf,
}

/// The column of the table that only takes numbers from the server, as SQL.
fn always_numbered<'a>(objects: &[&'a Object], table: &str) -> Option<&'a str> {
    let object = objects.iter().find(|object| object.kind == Kind::Table && object.name == table)?;
    let column = object.parts(PartKind::Column).find(|part| part.sql.contains("GENERATED ALWAYS AS IDENTITY"))?;
    column.sql.split(" INT").next()
}

/// What a table gets once its rows are there: that is faster, and the tables that a
/// foreign key leads to exist by then.
const LATER: [PartKind; 7] = [
    PartKind::Key,
    PartKind::Check,
    PartKind::Index,
    PartKind::ForeignKey,
    PartKind::Trigger,
    PartKind::Comment,
    PartKind::Owner,
];

impl Session {
    /// Writes everything as it was at one moment, whatever others change meanwhile.
    ///
    /// Only use this session to read afterwards, as it changes settings. `progress` gets
    /// the number of rows so far, and stops the dump by returning `false`.
    pub async fn dump(&mut self, dump: &Dump, progress: impl FnMut(usize) -> bool + Send) -> Result<Outcome> {
        for sql in settings_to_read(self.engine()) {
            self.exec(sql).await?;
        }
        let file = Unfinished::new(&dump.path)?;
        let written = self.write_dump(dump, file.part(), progress).await;
        let _ = self.exec("ROLLBACK").await;
        let count = written?;
        file.keep()?;
        Ok(Outcome { count, warning: None })
    }

    async fn write_dump(
        &mut self,
        dump: &Dump,
        path: &Path,
        progress: impl FnMut(usize) -> bool + Send,
    ) -> Result<usize> {
        let engine = self.engine();
        let structure = self.structure(&dump.schema).await?;
        let objects = chosen(&structure, &dump.tables)?;
        let mode = match engine {
            Engine::Mysql => self.rows("SELECT @@sql_mode").await?.first().map(|row| text(row, 0)).unwrap_or_default(),
            _ => String::new(),
        };
        // A connection starts in the mode of its server.
        let out = BufWriter::new(File::create(path)?);
        let mut script = Script { out, engine, modes: Modes::new(mode), is_strict: true };
        self.write_head(dump, &structure, &mut script.out).await?;

        if dump.with_structure {
            for object in &objects {
                let is_filled_later = object.kind == Kind::MaterializedView;
                let sql = if is_filled_later { format!("{}\nWITH NO DATA", object.sql) } else { object.sql.clone() };
                script.statement(&sql, object.kind.is_routine())?;
            }
        }

        script.set_strict(false)?;
        let mut rows = Rows {
            out: &mut script.out,
            progress,
            engine,
            head: String::new(),
            most: BATCH_ROWS,
            batch: 0,
            size: 0,
            count: 0,
            types: Vec::new(),
            floats: Floats::default(),
        };
        if dump.with_rows {
            let names: HashSet<&str> =
                objects.iter().filter(|object| object.kind == Kind::Table).map(|object| object.name.as_str()).collect();
            for table in parents_first(&structure.schema.tables, &names) {
                let written = table.columns.iter().filter(|column| !column.generated);
                let read: Vec<String> = written.clone().map(|column| exactly(engine, column)).collect();
                let columns: Vec<String> = written.map(|column| identifier(engine, &column.name)).collect();
                if columns.is_empty() {
                    continue;
                }
                let (columns, name) = (columns.join(", "), name_inside(engine, &dump.schema, &table.name));
                // A table has the rows of its partitions and heirs too, and they are dumped
                // by themselves. Numbers have to be accepted where the server gives them.
                let only = if engine == Engine::Postgres { "ONLY " } else { "" };
                rows.floats = Floats::of(engine, table.columns.iter().filter(|column| !column.generated));
                rows.head = format!("INSERT INTO {name} ({columns}){} VALUES", overriding(engine));
                rows.most = rows_together(engine, &dump.schema, table);
                let is_numbered = engine == Engine::SqlServer && table.columns.iter().any(|column| column.identity);
                if is_numbered {
                    writeln!(rows.out, "SET IDENTITY_INSERT {name} ON\nGO\n")?;
                }
                // The others have a word for this in the `INSERT`.
                let numbered = if engine == Engine::Cockroach { always_numbered(&objects, &table.name) } else { None };
                let numbers = |how: &str| {
                    numbered.map(|column| format!("ALTER TABLE {name} ALTER COLUMN {column} SET GENERATED {how};\n"))
                };
                if let Some(sql) = numbers("BY DEFAULT") {
                    writeln!(rows.out, "{sql}")?;
                }
                self.fetch(&format!("SELECT {} FROM {only}{name}", read.join(", ")), Window::ALL, &mut rows, false)
                    .await?;
                rows.end_statement()?;
                if is_numbered {
                    writeln!(rows.out, "SET IDENTITY_INSERT {name} OFF\nGO\n")?;
                }
                if let Some(sql) = numbers("ALWAYS") {
                    writeln!(rows.out, "{sql}")?;
                }
            }
        }
        let count = rows.count;

        let mut parts = |kind: PartKind| -> Result<()> {
            for object in &objects {
                for sql in object
                    .parts(kind)
                    .filter_map(|part| part.statement(&name_inside(engine, &dump.schema, &object.name)))
                {
                    script.statement(&sql, kind == PartKind::Trigger)?;
                }
            }
            Ok(())
        };
        if dump.with_structure {
            LATER.into_iter().try_for_each(&mut parts)?;
        }
        if dump.with_rows {
            parts(PartKind::Counter)?;
        }
        if dump.with_structure {
            for view in objects.iter().filter(|object| object.kind == Kind::MaterializedView) {
                let sql = format!("REFRESH MATERIALIZED VIEW {}", identifier(engine, &view.name));
                script.statement(&sql, false)?;
            }
        }
        if !engine.commits_changes_of_structure() {
            writeln!(script.out, "COMMIT;")?;
        }
        script.out.into_inner().map_err(|error| error.into_error())?.sync_all()?;
        Ok(count)
    }

    async fn write_head(&mut self, dump: &Dump, structure: &Structure, out: &mut impl Write) -> Result<()> {
        let engine = self.engine();
        let what = match dump.tables.as_slice() {
            [] => format!("schema {}", dump.schema),
            [table] => format!("table {table}"),
            tables => format!("tables {}", tables.join(", ")),
        };
        let mut notes = vec![format!("Dump of the {what} from {}", engine.label())];
        if dump.with_structure {
            notes.push("Owners, rights and storage settings are not in this file.".into());
            let is_chosen = |left: &&String| {
                dump.tables.is_empty() || dump.tables.iter().any(|table| left.ends_with(&format!(" on {table}")))
            };
            notes.extend(structure.left_out.iter().filter(is_chosen).map(|left| format!("Left out: {left}")));
            if engine.is_postgres_like() {
                let extensions = "SELECT extname FROM pg_extension WHERE extname <> 'plpgsql' ORDER BY 1";
                let extensions = self.rows(extensions).await?;
                notes.extend(extensions.iter().map(|row| format!("May need the extension {}", text(row, 0))));
            }
        }
        // A name can hold a line break. What follows it must not turn into SQL.
        for line in notes.iter().flat_map(|note| note.split(['\n', '\r'])) {
            writeln!(out, "-- {line}")?;
        }
        writeln!(out)?;
        for sql in settings_to_run(engine) {
            writeln!(out, "{sql};")?;
        }
        writeln!(out)?;
        Ok(())
    }
}

/// Starts the snapshot, and asks for values in a form that every server reads the same way.
pub(crate) fn settings_to_read(engine: Engine) -> &'static [&'static str] {
    match engine {
        // Its values have one form only.
        Engine::Cockroach => &["BEGIN TRANSACTION READ ONLY"],
        Engine::Postgres => &[
            "BEGIN ISOLATION LEVEL REPEATABLE READ, READ ONLY",
            "SET LOCAL datestyle = 'ISO'",
            "SET LOCAL intervalstyle = 'postgres'",
            "SET LOCAL bytea_output = 'hex'",
            "SET LOCAL extra_float_digits = 1",
            // Better an error than a file without the rows that this user may not see.
            "SET LOCAL row_security = off",
        ],
        Engine::Mysql => &[
            "SET SESSION time_zone = '+00:00'",
            "SET SESSION TRANSACTION ISOLATION LEVEL REPEATABLE READ",
            "START TRANSACTION WITH CONSISTENT SNAPSHOT",
        ],
        Engine::Sqlite => &["BEGIN"],
        // All times with a zone become those of Greenwich.
        Engine::DuckDb => &["SET TimeZone = 'UTC'", "BEGIN TRANSACTION READ ONLY"],
        Engine::SqlServer => &[
            // Not every database keeps old versions of its rows. Then others have to wait.
            "IF (SELECT snapshot_isolation_state FROM sys.databases WHERE database_id = DB_ID()) = 1
                 SET TRANSACTION ISOLATION LEVEL SNAPSHOT
             ELSE
                 SET TRANSACTION ISOLATION LEVEL REPEATABLE READ",
            "BEGIN TRANSACTION",
        ],
        Engine::Redshift | Engine::ClickHouse | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => &[],
    }
}

fn settings_to_run(engine: Engine) -> &'static [&'static str] {
    match engine {
        Engine::Cockroach => &["SET client_encoding = 'UTF8'", "SET check_function_bodies = off"],
        Engine::Postgres => &[
            "BEGIN",
            "SET LOCAL client_encoding = 'UTF8'",
            "SET LOCAL standard_conforming_strings = on",
            "SET LOCAL intervalstyle = 'postgres'",
            "SET LOCAL xmloption = content",
            // The body of a function can name a table that comes later.
            "SET LOCAL check_function_bodies = off",
        ],
        Engine::Mysql => &["SET NAMES utf8mb4", "SET time_zone = '+00:00'", "SET foreign_key_checks = 0"],
        // Inside of a transaction, this setting would do nothing.
        Engine::Sqlite => &["PRAGMA foreign_keys = OFF", "BEGIN"],
        Engine::DuckDb => &["BEGIN"],
        // The language of a login can swap day and month.
        Engine::SqlServer => &["SET XACT_ABORT ON", "SET DATEFORMAT ymd", "BEGIN TRANSACTION"],
        Engine::Redshift | Engine::ClickHouse | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => &[],
    }
}

/// The file, as far as it is written.
struct Script<W> {
    out: W,
    engine: Engine,
    /// Those of MySQL. Empty for the others.
    modes: Modes,
    is_strict: bool,
}

pub(crate) struct Modes {
    /// As the server has it. A routine or trigger keeps the mode that it was made in.
    own: String,
    /// For the rest. Rows can hold what the server refuses now, such as the date
    /// 0000-00-00, and a 0 that is not a wish for the next free number.
    pub(crate) lax: String,
}

impl Modes {
    pub(crate) fn new(own: String) -> Self {
        let refuses = ["STRICT_TRANS_TABLES", "STRICT_ALL_TABLES", "NO_ZERO_DATE", "NO_ZERO_IN_DATE"];
        let mut lax: Vec<&str> = own.split(',').filter(|mode| !mode.is_empty() && !refuses.contains(mode)).collect();
        lax.push("NO_AUTO_VALUE_ON_ZERO");
        Self { lax: lax.join(","), own }
    }
}

impl<W: Write> Script<W> {
    fn set_strict(&mut self, is_strict: bool) -> Result<()> {
        if self.engine == Engine::Mysql && is_strict != self.is_strict {
            let mode = if is_strict { &self.modes.own } else { &self.modes.lax };
            writeln!(self.out, "SET sql_mode = {};\n", literal(self.engine, &Value::Text(mode.clone())))?;
            self.is_strict = is_strict;
        }
        Ok(())
    }

    /// `has_body` says that there can be semicolons inside.
    fn statement(&mut self, sql: &str, has_body: bool) -> Result<()> {
        self.set_strict(has_body)?;
        let last = tokenize(sql, self.engine.dialect()).last().map(|last| last.kind);
        let line_break = if last == Some(TokenKind::Comment) { "\n" } else { "" };
        if has_body && self.engine == Engine::Mysql {
            writeln!(self.out, "DELIMITER ;;\n{sql}{line_break};;\nDELIMITER ;\n")?;
        } else if self.engine == Engine::SqlServer {
            // A view or a routine has to be alone in its batch.
            writeln!(self.out, "{sql}\nGO\n")?;
        } else {
            writeln!(self.out, "{sql}{line_break};\n")?;
        }
        Ok(())
    }
}

// ----------------------------------------------------------------------------
// What to write
// ----------------------------------------------------------------------------

/// All objects, or tables with their partitions and everything that these need.
fn chosen<'a>(structure: &'a Structure, tables: &[String]) -> Result<Vec<&'a Object>> {
    let objects = &structure.objects;
    if tables.is_empty() {
        return Ok(objects.iter().collect());
    }
    let find = |table: &String| {
        let found = objects.iter().position(|object| object.kind == Kind::Table && object.name == *table);
        found.ok_or_else(|| DbError::query(format!("The table {table} does not exist")))
    };
    let mut open = tables.iter().map(find).collect::<Result<Vec<_>>>()?;
    let needs = needs(objects, structure.engine.dialect());
    let is_partition_of = |object: &Object, parent: &str| {
        let parent = format!(" PARTITION OF {} ", identifier(structure.engine, parent));
        object.parts(PartKind::Options).any(|part| part.sql.contains(&parent))
    };
    let mut chosen: HashSet<usize> = open.iter().copied().collect();
    while let Some(index) = open.pop() {
        let partitions = objects.iter().enumerate().filter(|(_, other)| is_partition_of(other, &objects[index].name));
        let partitions = partitions.map(|(index, _)| index);
        let needed = needs[index].iter().copied().filter(|&need| {
            let kind = objects[need].kind;
            // A routine can name any table without needing it here.
            !kind.is_view() && (kind != Kind::Table || objects[index].kind == Kind::Table)
        });
        open.extend(partitions.chain(needed).filter(|&index| chosen.insert(index)));
    }
    Ok(objects.iter().enumerate().filter(|(index, _)| chosen.contains(index)).map(|(_, object)| object).collect())
}

/// Puts tables behind those that their foreign keys lead to. The keys may be there
/// already if the file only holds rows. In a circle, one table has to come too early.
fn parents_first<'a>(tables: &'a [Table], names: &HashSet<&str>) -> Vec<&'a Table> {
    // The rows of a foreign table are on another server.
    let is_wanted = |table: &&Table| table.kind == TableKind::Table && names.contains(table.name.as_str());
    let mut left: Vec<&Table> = tables.iter().filter(is_wanted).collect();
    let mut order = Vec::new();
    while !left.is_empty() {
        let waiting: HashSet<&str> = left.iter().map(|table| table.name.as_str()).collect();
        let is_ready = |table: &Table| {
            let mut parents = table.foreign_keys.iter().map(|key| key.target_table.as_str());
            parents.all(|parent| parent == table.name || !waiting.contains(parent))
        };
        let (mut ready, rest): (Vec<_>, Vec<_>) = left.into_iter().partition(|table| is_ready(table));
        left = rest;
        if ready.is_empty() {
            ready.push(left.remove(0));
        }
        order.extend(ready);
    }
    order
}

/// Writes rows as `INSERT` statements with many rows each.
struct Rows<W, P> {
    out: W,
    progress: P,
    engine: Engine,
    /// The statement up to the first row.
    head: String,
    /// How many rows go into one statement.
    most: usize,
    /// The rows and bytes in the statement so far.
    batch: usize,
    size: usize,
    count: usize,
    types: Vec<String>,
    floats: Floats,
}

impl<W: Write, P: FnMut(usize) -> bool> Rows<W, P> {
    fn end_statement(&mut self) -> Result<()> {
        if self.batch > 0 {
            writeln!(self.out, "{}\n", if self.engine == Engine::SqlServer { "\nGO" } else { ";" })?;
        }
        (self.batch, self.size) = (0, 0);
        match (self.progress)(self.count) {
            true => Ok(()),
            false => Err(DbError::new(ErrorKind::Cancelled, "The dump was stopped")),
        }
    }
}

impl<W: Write + Send, P: FnMut(usize) -> bool + Send> Sink for Rows<W, P> {
    fn begin(&mut self, columns: Vec<Column>) -> Result<()> {
        self.types = columns.into_iter().map(|column| column.type_name).collect();
        Ok(())
    }

    fn row(&mut self, mut row: Vec<Value>) -> Result<Flow> {
        self.floats.shorten(&mut row);
        let values = row.iter().zip(&self.types).map(|(value, name)| literal_of(self.engine, name, value));
        let values: Vec<String> = values.collect();
        let values = values.join(", ");
        match self.batch {
            0 => write!(self.out, "{}\n({values})", self.head)?,
            _ => write!(self.out, ",\n({values})")?,
        }
        self.batch += 1;
        self.count += 1;
        self.size += values.len();
        if self.batch == self.most || self.size >= BATCH_BYTES {
            self.end_statement()?;
        }
        Ok(Flow::Continue)
    }
}
