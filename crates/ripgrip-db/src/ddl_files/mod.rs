//! SQL files as a data source: what the statements in them create, without a database.
//!
//! The files are read in the order of their paths, and each statement changes what those before it have made. So both
//! kinds of folders work: one file for each object, and migrations that build on each other. SQLite reads its files
//! itself, in a database in memory. For the others, [`reader`] knows the statements that matter.
//!
//! Somebody has written these files by hand, and a server writes the same table in another way. Before two schemas are
//! compared, [`adopt`] gives the files the words of the server wherever both mean the same.

mod adopt;
mod column;
mod meaning;
mod oracle;
mod reader;
mod types;
mod write;

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    iter::repeat_n,
    path::{Path, PathBuf},
    time::SystemTime,
};

use ripgrip_sql::{Token, TokenKind, outline::Outline, split, tokenize, unquote};

pub(crate) use adopt::adopt;
pub use reader::Spot;
pub use write::{FileChange, changes, export};

use self::reader::{Entry, Reader, argument_types, foreign_key};
use crate::{
    Catalog, ColumnInfo, DataSource, DbError, Engine, ErrorKind, ForeignKey, Index, Other, OtherKind, Result, Routine,
    RoutineKind, Schema, Session, Table, TableKind,
    code::Names,
    complete::identifier,
    structure::{Kind, Object, PartKind, Place, Structure, read_check, read_foreign_key, read_unique},
    text_file::TextFormat,
    text_search::{files_in, natural_key},
    words::Words,
};

/// A file with more than this is a dump with rows, and no definition that somebody wants to read.
const MAX_SIZE: u64 = 20 * 1024 * 1024;

/// What the files of a data source create.
#[derive(Debug, Clone, Default)]
pub struct Model {
    pub catalog: Catalog,
    pub(crate) structures: Vec<Structure>,
    places: Vec<PlaceOf>,
    /// The files that could not be read, and the statements that SQLite did not take.
    pub problems: Vec<String>,
}

#[derive(Debug, Clone)]
struct PlaceOf {
    schema: String,
    kind: Kind,
    name: String,
    arguments: String,
    /// In the order of the statements.
    spots: Vec<Spot>,
}

impl Model {
    pub(crate) fn structure(&self, schema: &str) -> Option<&Structure> {
        self.structures.iter().find(|structure| structure.schema.name == schema)
    }

    /// The statements that made an object what it is, the first one first.
    pub fn spots(&self, schema: &str, kind: Kind, name: &str, arguments: &str) -> &[Spot] {
        let is_it = |place: &&PlaceOf| {
            (place.kind, &*place.schema, &*place.name, &*place.arguments) == (kind, schema, name, arguments)
        };
        self.places.iter().find(is_it).map(|place| &place.spots[..]).unwrap_or_default()
    }

    /// Those of a table or a view, whichever has this name.
    pub fn spots_of_table(&self, schema: &str, name: &str) -> &[Spot] {
        let kinds = [Kind::Table, Kind::View, Kind::MaterializedView];
        kinds.into_iter().map(|kind| self.spots(schema, kind, name, "")).find(|spots| !spots.is_empty()).unwrap_or(&[])
    }

    fn keep(&mut self, schema: &str, object: &Object, mut spots: Vec<Spot>) {
        // One statement can change several columns.
        spots.dedup();
        self.places.push(PlaceOf {
            schema: schema.to_owned(),
            kind: object.kind,
            name: object.name.clone(),
            arguments: object.arguments.clone(),
            spots,
        });
    }
}

/// Which files there are and when somebody has changed them last. Another one means that the files have to be read again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stamp(Vec<(PathBuf, u64, Option<SystemTime>)>);

pub fn stamp(paths: &[PathBuf]) -> Stamp {
    let of = |path: PathBuf| {
        let about = std::fs::metadata(&path).ok();
        let changed = about.as_ref().and_then(|about| about.modified().ok());
        (path, about.map(|about| about.len()).unwrap_or_default(), changed)
    };
    Stamp(sql_files(paths).into_iter().map(of).collect())
}

/// The SQL files in these folders, and the files that are named themselves.
pub(crate) fn sql_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    let is_sql = |path: &PathBuf| {
        let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default();
        ["sql", "ddl"].iter().any(|known| extension.eq_ignore_ascii_case(known)) || paths.contains(path)
    };
    let mut files: Vec<PathBuf> = files_in(paths, MAX_SIZE).filter(is_sql).collect();
    files.sort_by_cached_key(|path| natural_key(&path.to_string_lossy()));
    files.dedup();
    files
}

pub(crate) fn read_text(path: &Path) -> Result<(String, TextFormat)> {
    let bytes =
        std::fs::read(path).map_err(|error| DbError::new(ErrorKind::Io, format!("{}: {error}", path.display())))?;
    TextFormat::decode(&bytes, None)
}

/// Reads the files of a data source.
pub async fn read(source: &DataSource) -> Result<Model> {
    let mut problems = Vec::new();
    let mut texts = Vec::new();
    for path in sql_files(&source.files) {
        match read_text(&path) {
            Ok((text, _)) => texts.push((path, without_way_back(text))),
            Err(error) => problems.push(error.message),
        }
    }
    let missing = source.files.iter().filter(|path| !path.exists());
    problems.extend(missing.map(|path| format!("{} does not exist", path.display())));
    let mut model = match source.engine {
        engine @ (Engine::Sqlite | Engine::DuckDb) => in_memory(engine, texts, &mut problems).await?,
        engine => {
            let mut reader = Reader::new(engine, &source.first_schema());
            for (path, text) in texts {
                reader.file(path, &text);
            }
            finish(reader)
        }
    };
    model.problems = problems;
    Ok(model)
}

/// goose, sql-migrate and dbmate keep in one file what a migration does and how to take it back. Only a comment tells
/// where that starts. Blanks take its place, so that everything else stays where it is.
fn without_way_back(text: String) -> String {
    let marker = |line: &str| {
        let words = line.trim().strip_prefix("--")?.trim_start().to_lowercase();
        let is = |markers: [&str; 3]| markers.iter().any(|marker| words.starts_with(marker));
        match is(["+goose down", "+migrate down", "migrate:down"]) {
            true => Some(true),
            false => is(["+goose up", "+migrate up", "migrate:up"]).then_some(false),
        }
    };
    if !text.lines().any(|line| marker(line) == Some(true)) {
        return text;
    }
    let (mut kept, mut is_back) = (String::with_capacity(text.len()), false);
    for line in text.split_inclusive('\n') {
        is_back = marker(line).unwrap_or(is_back);
        match is_back {
            true => kept.extend(line.chars().flat_map(|c| repeat_n(if c == '\n' { c } else { ' ' }, c.len_utf8()))),
            false => kept += line,
        }
    }
    kept
}

// ----------------------------------------------------------------------------
// SQLite and DuckDB
// ----------------------------------------------------------------------------

/// A statement in one of the files.
struct Written {
    spot: Spot,
    sql: String,
    /// For the list of problems.
    place: String,
    error: Option<String>,
}

/// Both work inside of the app, so an empty database can tell what the files create. Only what creates something runs.
/// A file can also hold rows, or open another database.
async fn in_memory(engine: Engine, texts: Vec<(PathBuf, String)>, problems: &mut Vec<String>) -> Result<Model> {
    let mut session = Session::for_files(engine)?;
    let mut all = Vec::new();
    for (file, text) in texts {
        let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        for statement in split(&text, engine.dialect()) {
            let sql = text[statement.range.clone()].to_owned();
            let words = Words::new(engine, &sql);
            if ["CREATE", "ALTER", "COMMENT ON", "DROP"].iter().any(|start| words.is_at(0, start)) {
                let line = text[..statement.range.start].matches('\n').count() + 1;
                let spot = Spot { file: file.clone(), range: statement.range };
                all.push(Written { spot, sql, place: format!("{name}:{line}"), error: None });
            }
        }
    }
    // The file of a table can come before that of its type, or of another table that it refers to.
    let mut left: Vec<usize> = (0..all.len()).collect();
    loop {
        let mut failed = Vec::new();
        for index in left.iter().copied() {
            let Written { sql, error, .. } = &mut all[index];
            *error = session.exec(sql).await.err().map(|error| error.message);
            // Later, this would drop what has come in the place of the old one.
            if error.is_some() && !Words::new(engine, sql).is_at(0, "DROP") {
                failed.push(index);
            }
        }
        let is_stuck = failed.len() == left.len();
        left = failed;
        if left.is_empty() || is_stuck {
            break;
        }
    }

    let mut spots: Vec<(String, String, Spot)> = Vec::new();
    for Written { spot, sql, place, error } in all {
        match error {
            Some(error) => problems.push(format!("{place}: {error}")),
            None => spots.extend(about(engine, &sql).map(|(schema, name)| (schema, name, spot))),
        }
    }
    let mut model = Model { catalog: session.introspect().await?, ..Model::default() };
    model.catalog.databases.clear();
    for schema in model.catalog.schemas.iter().map(|schema| schema.name.clone()).collect::<Vec<_>>() {
        let structure = session.structure(&schema).await?;
        for object in &structure.objects {
            let is_it = |(of, name, _): &&(String, String, Spot)| {
                *of == schema.to_lowercase() && *name == object.name.to_lowercase()
            };
            model.keep(&schema, object, spots.iter().filter(is_it).map(|(.., spot)| spot.clone()).collect());
        }
        model.structures.push(Structure { is_written: true, ..structure });
    }
    Ok(model)
}

/// The schema and the name of what a statement creates or changes, in lower case. For a part of a table it is the table.
fn about(engine: Engine, sql: &str) -> Option<(String, String)> {
    let mut words = Words::new(engine, sql);
    let is_column = words.is_at(0, "COMMENT ON COLUMN");
    if is_column {
        words.at = 3;
    } else {
        words.take_until(&["TABLE", "VIEW", "INDEX", "TRIGGER", "SEQUENCE", "TYPE", "FUNCTION", "MACRO"]);
        let is_part = words.is_at(words.at, "INDEX") || words.is_at(words.at, "TRIGGER");
        // `MACRO TABLE` is one that returns rows.
        if !words.take("MACRO TABLE") {
            words.at += 1;
        }
        words.skip(&["IF NOT EXISTS", "IF EXISTS"]);
        if is_part {
            words.take_until(&["ON"]);
            words.at += 1;
        }
    }
    let mut path = words.table()?.0;
    if is_column {
        path.pop();
    }
    let name = path.pop()?.to_lowercase();
    Some((path.pop().map_or_else(|| "main".to_owned(), |schema| schema.to_lowercase()), name))
}

// ----------------------------------------------------------------------------
// The others
// ----------------------------------------------------------------------------

fn finish(reader: Reader) -> Model {
    let Reader { engine, home, schemas, mut entries, left_out, .. } = reader;
    find_columns_of_partitions(engine, &mut entries);
    let mut by_schema: BTreeMap<String, Vec<Entry>> = schemas.into_iter().map(|schema| (schema, Vec::new())).collect();
    for entry in entries {
        by_schema.entry(entry.schema.clone()).or_default().push(entry);
    }
    let mut model = Model::default();
    for (name, mut entries) in by_schema {
        let own: HashSet<String> = entries.iter().map(|entry| entry.object.name.clone()).collect();
        let mut schema = Schema { name: name.clone(), ..Schema::default() };
        for entry in &mut entries {
            settle(engine, &name, &own, entry);
            schema.others.extend(others(engine, &entry.object));
            schema.routines.extend(routine(engine, &entry.object));
            schema.tables.extend(entry.table.take());
            model.keep(&name, &entry.object, std::mem::take(&mut entry.spots));
        }
        schema.tables.sort_by(|a, b| a.name.cmp(&b.name));
        schema.routines.sort_by(|a, b| (&a.name, &a.arguments).cmp(&(&b.name, &b.arguments)));
        schema.others.sort_by(|a, b| (a.kind, &a.table, &a.name).cmp(&(b.kind, &b.table, &b.name)));
        let objects =
            crate::structure::in_order(entries.into_iter().map(|entry| entry.object).collect(), engine.dialect());
        let left_out = left_out.iter().filter(|(schema, _)| *schema == name).map(|(_, what)| what.clone()).collect();
        model.catalog.schemas.push(schema.clone());
        model.structures.push(Structure { engine, schema, objects, left_out, is_written: true });
    }
    model.catalog.default_schema = Some(home);
    find_targets(&mut model.catalog);
    find_view_columns(engine, &mut model);
    for structure in &mut model.structures {
        let known = model.catalog.schemas.iter().find(|schema| schema.name == structure.schema.name);
        structure.schema = known.cloned().unwrap_or_default();
    }
    model
}

/// The file of a partition can come before that of its table.
fn find_columns_of_partitions(engine: Engine, entries: &mut [Entry]) {
    let parent = |entry: &Entry| {
        let options = entry.object.parts(PartKind::Options).next()?;
        let mut words = Words::new(engine, &options.sql);
        words.take("TABLE PARTITION OF").then_some(())?;
        let (schema, name) = words.path()?;
        Some((schema.unwrap_or_else(|| entry.schema.clone()), name))
    };
    // A partition can have partitions as well.
    for _ in 0..3 {
        for index in 0..entries.len() {
            let is_empty = entries[index].table.as_ref().is_some_and(|table| table.columns.is_empty());
            let Some(parent) = parent(&entries[index]).filter(|_| is_empty) else { continue };
            let table = entries.iter().find(|entry| (&entry.schema, &entry.object.name) == (&parent.0, &parent.1));
            let columns = table.and_then(|entry| Some(entry.table.as_ref()?.columns.clone())).unwrap_or_default();
            if let Some(table) = &mut entries[index].table {
                table.columns = columns;
            }
        }
    }
}

/// Puts an entry into the form that the structure of a server has.
fn settle(engine: Engine, schema: &str, own: &HashSet<String>, entry: &mut Entry) {
    let object = &mut entry.object;
    if engine != Engine::SqlServer {
        let inside = |sql: &str| inside(engine, sql, schema, own);
        object.sql = inside(&object.sql);
        object.parts.iter_mut().for_each(|part| part.sql = inside(&part.sql));
        let columns = entry.table.iter_mut().flat_map(|table| &mut table.columns);
        columns.for_each(|info| {
            info.default = info.default.as_deref().map(inside);
            info.type_name = inside(&info.type_name);
        });
    }
    let Some(table) = &mut entry.table else { return };
    for part in &object.parts {
        match part.kind {
            PartKind::ForeignKey => {
                let Some((columns, (target_schema, target_table), target_columns, _)) =
                    foreign_key(engine, &part.sql, schema)
                else {
                    continue;
                };
                let rules = read_foreign_key(engine, &part.sql).map(|key| key.rules).unwrap_or_default();
                let name = part.known_as().to_owned();
                table.foreign_keys.push(ForeignKey {
                    name,
                    columns,
                    target_schema,
                    target_table,
                    target_columns,
                    rules,
                });
            }
            PartKind::Key => {
                // Both are read in the same way.
                let sql = part.sql.replacen("PRIMARY KEY", "UNIQUE", 1);
                let index = read_unique(engine, &sql).unwrap_or_default();
                table.indexes.push(Index { name: part.known_as().to_owned(), details: Default::default(), ..index });
            }
            PartKind::Index => {
                let index = crate::structure::read_index(engine, &part.sql).unwrap_or_default();
                let partial = !index.details.filter.is_empty();
                table.indexes.push(Index { name: part.name.clone(), partial, details: Default::default(), ..index });
            }
            _ => {}
        }
    }
    if object.kind != Kind::Table {
        return;
    }
    let lines: Vec<String> = object
        .parts
        .iter()
        .filter(|part| part.place == Place::Inside && part.kind != PartKind::Options)
        .map(|part| format!("    {}", part.sql))
        .collect();
    let options = object.parts(PartKind::Options).next().map(|part| part.sql.clone()).unwrap_or_default();
    let name = crate::structure::name_inside(engine, schema, &object.name);
    let body = if lines.is_empty() { " ()".to_owned() } else { format!(" (\n{}\n)", lines.join(",\n")) };
    object.sql = match engine {
        // What kind of table it is comes first there.
        Engine::Postgres | Engine::Redshift => {
            let what = ["UNLOGGED TABLE", "FOREIGN TABLE", "TABLE"].into_iter().find(|what| options.starts_with(what));
            let what = what.unwrap_or("TABLE");
            let tail = options.strip_prefix(what).unwrap_or_default();
            let is_partition = tail.trim_start().to_uppercase().starts_with("PARTITION OF");
            format!("CREATE {what} {name}{}{tail}", if is_partition { "" } else { &body })
        }
        Engine::Oracle => crate::oracle::table_sql(&name, if lines.is_empty() { "" } else { &body }, &options),
        _ => format!("CREATE TABLE {name}{body} {options}").trim_end().to_owned(),
    };
}

/// The SQL without the name of its own schema in front of what is in it.
fn inside(engine: Engine, sql: &str, schema: &str, own: &HashSet<String>) -> String {
    let dialect = engine.dialect();
    let tokens = tokenize(sql, dialect);
    let name = |at: usize| {
        let token: &Token = tokens.get(at)?;
        let is_name = matches!(token.kind, TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Keyword);
        is_name.then(|| unquote(&sql[token.range()]))
    };
    let is_dot = |at: usize| tokens.get(at).is_some_and(|token| &sql[token.range()] == ".");
    let is_own = |name: String| own.iter().any(|own| own.eq_ignore_ascii_case(&name));
    let mut plain = String::with_capacity(sql.len());
    let mut at = 0;
    while let Some(token) = tokens.get(at) {
        let follows_dot = at > 0 && is_dot(at - 1);
        let is_schema = name(at).is_some_and(|name| name.eq_ignore_ascii_case(schema));
        if is_schema && !follows_dot && is_dot(at + 1) && name(at + 2).is_some_and(is_own) {
            at += 2;
            continue;
        }
        let text = &sql[token.range()];
        // `nextval('shop.orders_id_seq'::regclass)`
        let is_reference = token.kind == TokenKind::String && plain.to_lowercase().trim_end().ends_with("nextval(");
        match text.strip_prefix('\'').and_then(|text| text.strip_suffix('\'')).filter(|_| is_reference) {
            Some(path) => {
                let start = [format!("{schema}."), format!("{}.", identifier(engine, schema))];
                let path = start.iter().find_map(|start| path.strip_prefix(start.as_str())).unwrap_or(path);
                plain += &format!("'{path}'");
            }
            None => plain += text,
        }
        at += 1;
    }
    plain
}

/// `REFERENCES customers` means its primary key.
fn find_targets(catalog: &mut Catalog) {
    let keys: BTreeMap<(String, String), Vec<String>> = catalog
        .schemas
        .iter()
        .flat_map(|schema| schema.tables.iter().map(move |table| (schema, table)))
        .map(|(schema, table)| {
            let key = table.columns.iter().filter(|info| info.primary_key).map(|info| info.name.clone());
            ((schema.name.to_lowercase(), table.name.to_lowercase()), key.collect())
        })
        .collect();
    let tables = catalog.schemas.iter_mut().flat_map(|schema| &mut schema.tables);
    for key in tables.flat_map(|table| &mut table.foreign_keys).filter(|key| key.target_columns.is_empty()) {
        let target = (key.target_schema.to_lowercase(), key.target_table.to_lowercase());
        key.target_columns = keys.get(&target).cloned().unwrap_or_default();
    }
}

/// The columns of a view are those of its query. Views can read each other, so it takes as many rounds as they are
/// stacked high.
fn find_view_columns(engine: Engine, model: &mut Model) {
    let views: Vec<(String, String, String)> = model
        .structures
        .iter()
        .flat_map(|structure| structure.objects.iter().map(move |object| (structure, object)))
        .filter(|(_, object)| object.kind.is_view())
        .map(|(structure, object)| (structure.schema.name.clone(), object.name.clone(), object.sql.clone()))
        .collect();
    let mut open: BTreeSet<usize> = (0..views.len()).collect();
    loop {
        let mut found = Vec::new();
        for &index in &open {
            if let Some(columns) = view_columns(engine, &model.catalog, &views[index].2) {
                found.push((index, columns));
            }
        }
        if found.is_empty() {
            return;
        }
        for (index, columns) in found {
            open.remove(&index);
            let (schema, name, _) = &views[index];
            let tables = model.catalog.schemas.iter_mut().filter(|known| known.name == *schema);
            let table = tables.flat_map(|schema| &mut schema.tables).find(|table: &&mut Table| table.name == *name);
            table.into_iter().for_each(|table| table.columns.clone_from(&columns));
        }
    }
}

fn view_columns(engine: Engine, catalog: &Catalog, sql: &str) -> Option<Vec<ColumnInfo>> {
    let mut words = Words::new(engine, sql);
    words.take_until(&["VIEW"]);
    words.at += 1;
    words.path()?;
    // `CREATE VIEW totals (day, amount) AS …`
    let given = words.take_group().map(|group| {
        let words = Words::new(engine, group);
        let names = words.tokens.iter().filter(|token| token.kind != TokenKind::Punct);
        names.map(|token| unquote(&group[token.range()])).collect::<Vec<_>>()
    });
    words.take_until(&["AS"]);
    let start = words.tokens.get(words.at + 1)?.start;
    let outline = Outline::new(sql, start..sql.len(), engine.dialect())?;
    let names = Names::new(&outline, engine, Some(catalog));
    let main = outline.queries.iter().position(|query| query.parent.is_none())?;
    let fields = names.result(main)?;
    let columns = fields.iter().enumerate().filter_map(|(at, field)| {
        let name = given.as_ref().and_then(|given| given.get(at).cloned()).or(field.name.clone())?;
        let type_name = field.info.map(|info| info.type_name.clone()).unwrap_or_default();
        Some(ColumnInfo { name, type_name, ..ColumnInfo::default() })
    });
    Some(columns.collect())
}

fn routine(engine: Engine, object: &Object) -> Option<Routine> {
    let kind = match object.kind {
        Kind::Function => RoutineKind::Function,
        Kind::Procedure => RoutineKind::Procedure,
        _ => return None,
    };
    let mut words = Words::new(engine, &object.sql);
    words.take_until(&["FUNCTION", "PROCEDURE", "PROC"]);
    words.at += 1;
    words.path()?;
    // SQL Server does not need parentheses for the arguments of a procedure.
    let arguments = match words.take_group() {
        Some(group) => group[1..group.len().saturating_sub(1).max(1)].to_owned(),
        None if engine == Engine::SqlServer => words.take_until(&["AS", "WITH"]).to_owned(),
        None => String::new(),
    };
    let arguments = arguments.split_whitespace().collect::<Vec<_>>().join(" ");
    let is_table = engine == Engine::SqlServer && words.take("RETURNS") && words.has("TABLE");
    Some(Routine { name: object.name.clone(), arguments, kind, is_table })
}

/// What the explorer lists next to the tables.
fn others(engine: Engine, object: &Object) -> Vec<Other> {
    let known = OtherKind::of(engine, false);
    let other = |kind, name: &str, table: &str, detail: String| Other {
        kind,
        name: name.to_owned(),
        table: table.to_owned(),
        detail,
        is_disabled: false,
    };
    let mut others = Vec::new();
    for part in &object.parts {
        match part.kind {
            PartKind::Check => {
                let detail = read_check(engine, &part.sql).map(|check| format!("CHECK ({})", check.condition));
                others.push(other(OtherKind::Check, part.known_as(), &object.name, detail.unwrap_or_default()));
            }
            PartKind::Trigger => {
                let mut words = Words::new(engine, &part.sql);
                words.take_until(&["BEFORE", "AFTER", "INSTEAD", "FOR"]);
                let when = words.take_until(&["ON", "OF", "AS", "FOR EACH"]).to_uppercase();
                others.push(other(OtherKind::Trigger, &part.name, &object.name, when));
            }
            _ => {}
        }
    }
    match object.kind {
        Kind::Sequence => others.push(other(OtherKind::Sequence, &object.name, "", String::new())),
        Kind::Type => {
            let detail = if object.sql.to_uppercase().contains(" AS ENUM") { "ENUM" } else { "" };
            others.push(other(OtherKind::Type, &object.name, "", detail.to_owned()));
        }
        _ => {}
    }
    others.retain(|other| known.contains(&other.kind));
    others
}

/// The kind of a table in the catalog, as the structure calls it.
pub fn kind_of(kind: TableKind) -> Kind {
    match kind {
        TableKind::Table | TableKind::ForeignTable => Kind::Table,
        TableKind::View => Kind::View,
        TableKind::MaterializedView => Kind::MaterializedView,
    }
}

/// The types of the arguments of a routine, by which [`Model::spots`] knows it.
pub fn routine_types(engine: Engine, arguments: &str) -> String {
    argument_types(engine, &format!("({arguments})"))
}
