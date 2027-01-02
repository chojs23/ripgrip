//! Changes the files so that they create what a comparison wants.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    path::{Path, PathBuf},
};

use ripgrip_sql::split;

use super::{Model, Spot, adopt::sequence, column::column, read, read_text};
use crate::{
    DataSource, DbError, Engine, ErrorKind, Result,
    compare::{Change, Comparison, Difference},
    complete::identifier,
    ddl::as_script,
    structure::{Kind, Object, PartKind, Structure, enter, name_inside},
    text_file::{TextFormat, write_over},
    words::Words,
};

/// What happens to a file. The user sees this before anything is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: PathBuf,
    /// `None` for a new file.
    pub before: Option<String>,
    /// `None` if nothing is left in it, so that it goes away.
    pub after: Option<String>,
}

impl FileChange {
    /// Writes the file, unless somebody else has changed it meanwhile.
    pub fn write(&self) -> Result<()> {
        let problem = |error: std::io::Error| DbError::new(ErrorKind::Io, format!("{}: {error}", self.path.display()));
        let (now, format) = match self.path.exists() {
            true => read_text(&self.path).map(|(text, format)| (Some(text), Some(format)))?,
            false => (None, None),
        };
        if now != self.before {
            let message = format!("The file {} has changed meanwhile", self.path.display());
            return Err(DbError::new(ErrorKind::Io, message));
        }
        let Some(after) = &self.after else { return std::fs::remove_file(&self.path).map_err(problem) };
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder).map_err(problem)?;
        }
        let bytes = match format {
            Some(format) => format.encode(after)?,
            None => TextFormat::default().encode(after)?,
        };
        write_over(&self.path, &bytes).map_err(problem)
    }
}

/// How the files have to change for the chosen differences. The comparison has them as its target.
pub fn changes(
    source: &DataSource,
    files: &Model,
    comparison: &Comparison,
    is_chosen: impl Fn(usize) -> bool,
) -> Result<Vec<FileChange>> {
    let schema = comparison.target_schema();
    let serials = serials(source.engine, comparison.model());
    let mut book = Book { source, serials: &serials, files: BTreeMap::new() };
    let chosen = comparison.differences.iter().enumerate().filter(|(index, _)| is_chosen(*index));
    let chosen: Vec<&Difference> = chosen.map(|(_, difference)| difference).collect();
    let is_sequence = |difference: &&&Difference| difference.kind == Kind::Sequence;
    for difference in chosen.iter().filter(|difference| !is_sequence(difference)) {
        let spots = files.spots(schema, difference.kind, &difference.name, &difference.arguments);
        let wanted = comparison.wanted(difference).filter(|_| difference.change != Change::Drop);
        book.put(schema, spots, wanted)?;
    }

    // The statement of a table can have made a sequence as well. So both have to change together.
    let table_of = |sequence: &str| {
        let made = files.spots(schema, Kind::Sequence, sequence, "").first()?;
        let tables = files.structure(schema)?.objects.iter().filter(|object| object.kind == Kind::Table);
        tables.map(|table| table.name.as_str()).find(|name| files.spots(schema, Kind::Table, name, "").contains(made))
    };
    let is_table = |difference: &&&Difference| difference.kind == Kind::Table;
    let mut tables: BTreeSet<&str> = chosen.iter().filter(is_table).map(|table| table.name.as_str()).collect();
    for table in chosen.iter().filter(is_sequence).filter_map(|sequence| table_of(&sequence.name)) {
        let wanted = comparison.model().iter().find(|object| object.kind == Kind::Table && object.name == table);
        if tables.insert(table) && wanted.is_some() {
            book.put(schema, files.spots(schema, Kind::Table, table, ""), wanted)?;
        }
    }
    let known = files.structure(schema).into_iter().flat_map(|structure| &structure.objects);
    let known: Vec<&Object> = known.filter(|object| object.kind == Kind::Sequence).collect();
    let moved = known
        .iter()
        .map(|object| object.name.as_str())
        .filter(|name| table_of(name).is_some_and(|table| tables.contains(table)));
    let names: BTreeSet<&str> =
        chosen.iter().filter(is_sequence).map(|found| found.name.as_str()).chain(moved).collect();
    for name in names {
        let is_it = |object: &&Object| object.kind == Kind::Sequence && object.name == name;
        let is_gone =
            chosen.iter().any(|found| is_sequence(&found) && found.name == name && found.change == Change::Drop);
        let is_told = serials.iter().any(|serial| serial.sequence == name && tables.contains(serial.table));
        let old = known.iter().copied().find(|object| object.name == name);
        let wanted = comparison.model().iter().find(is_it).or(old).filter(|_| !is_gone && !is_told);
        let of_table = table_of(name).map(|table| files.spots(schema, Kind::Table, table, "")).unwrap_or_default();
        let spots = files.spots(schema, Kind::Sequence, name, "").iter().filter(|spot| !of_table.contains(spot));
        book.put(schema, &spots.cloned().collect::<Vec<_>>(), wanted)?;
    }
    Ok(book.finish())
}

/// One file for each object of a schema, in the first folder of the data source. What files there create already
/// changes in its place, and only if it is different.
pub async fn export(source: &DataSource, structure: &Structure) -> Result<Vec<FileChange>> {
    let files = read(source).await?;
    if let Some(known) = files.structure(&structure.schema.name) {
        let comparison = Comparison::new(structure.clone(), known.clone());
        let is_wanted = |index: usize| comparison.differences[index].change != Change::Drop;
        return changes(source, &files, &comparison, is_wanted);
    }
    let serials = serials(source.engine, &structure.objects);
    let mut book = Book { source, serials: &serials, files: BTreeMap::new() };
    let is_told =
        |object: &&Object| object.kind == Kind::Sequence && serials.iter().any(|serial| serial.sequence == object.name);
    for object in structure.objects.iter().filter(|object| !is_told(object)) {
        book.add(&structure.schema.name, object)?;
    }
    Ok(book.finish())
}

/// A column of PostgreSQL that `serial` says in one word, together with its sequence.
struct Serial<'a> {
    table: &'a str,
    sequence: &'a str,
    /// The clause of the column, as the server writes it.
    long: &'a str,
    short: String,
}

fn serials(engine: Engine, objects: &[Object]) -> Vec<Serial<'_>> {
    if engine != Engine::Postgres {
        return Vec::new();
    }
    let sequences = objects.iter().filter(|object| object.kind == Kind::Sequence);
    sequences.filter_map(|object| serial(engine, objects, object)).collect()
}

/// `None` for a sequence that `serial` would not make in the same way.
fn serial<'a>(engine: Engine, objects: &'a [Object], object: &'a Object) -> Option<Serial<'a>> {
    let owner = object.parts(PartKind::Owner).next()?;
    let mut words = Words::new(engine, &owner.sql);
    words.take_until(&["OWNED BY"]);
    words.take("OWNED BY").then_some(())?;
    let (table, name) = words.path()?;
    let table = objects.iter().find(|other| other.kind == Kind::Table && Some(&other.name) == table.as_ref())?;
    let part = table.parts(PartKind::Column).find(|part| part.name == name)?;
    let info = column(engine, &part.sql)?.info;
    let word = match info.type_name.as_str() {
        "integer" => "serial",
        "bigint" => "bigserial",
        "smallint" => "smallserial",
        _ => return None,
    };
    let usual = format!("CREATE SEQUENCE usual AS {}", info.type_name);
    let next = format!("nextval('{}'", identifier(engine, &object.name));
    let is_usual = object.name == format!("{}_{name}_seq", table.name)
        && info.not_null
        && info.default.is_some_and(|default| default.contains(&next))
        && sequence(engine, &object.sql) == sequence(engine, &usual)
        && table.sql.contains(&format!("\n    {}", part.sql));
    let short = format!("{} {word}", identifier(engine, &name));
    is_usual.then_some(Serial { table: &table.name, sequence: &object.name, long: &part.sql, short })
}

/// Everything that makes the object, as a script.
fn definition(source: &DataSource, schema: &str, object: &Object, serials: &[Serial]) -> String {
    let engine = source.engine;
    let table = name_inside(engine, schema, &object.name);
    let parts = object.parts.iter().filter(|part| part.kind != PartKind::Counter);
    let own = serials.iter().filter(|serial| object.kind == Kind::Table && serial.table == object.name);
    let sql = own.fold(object.sql.clone(), |sql, serial| {
        sql.replacen(&format!("\n    {}", serial.long), &format!("\n    {}", serial.short), 1)
    });
    let statements: Vec<String> = std::iter::once(sql).chain(parts.filter_map(|part| part.statement(&table))).collect();
    let script = as_script(engine, &statements);
    let home = source.first_schema();
    match enter(engine, schema).filter(|_| schema != home) {
        // The names in it have no schema of their own.
        Some(enter_it) => {
            let leave = match engine {
                Engine::Mysql | Engine::Oracle => enter(engine, &home).unwrap_or_default(),
                _ => "RESET search_path".to_owned(),
            };
            format!("{enter_it};\n\n{script}\n{leave};\n")
        }
        None => script,
    }
}

struct Book<'a> {
    source: &'a DataSource,
    serials: &'a [Serial<'a>],
    /// The text of each file as it was, as it will be, and the places in the old one that get another text.
    files: BTreeMap<PathBuf, Page>,
}

#[derive(Default)]
struct Page {
    before: Option<String>,
    /// `None` takes a statement away.
    edits: Vec<(Range<usize>, Option<String>)>,
    added: String,
}

impl Book<'_> {
    fn page(&mut self, path: &Path) -> Result<&mut Page> {
        if !self.files.contains_key(path) {
            let before = if path.exists() { Some(read_text(path)?.0) } else { None };
            self.files.insert(path.to_owned(), Page { before, ..Page::default() });
        }
        Ok(self.files.get_mut(path).expect("just inserted"))
    }

    /// `None` takes the object away.
    fn put(&mut self, schema: &str, spots: &[Spot], wanted: Option<&Object>) -> Result<()> {
        match wanted {
            Some(object) if spots.is_empty() => self.add(schema, object),
            wanted => {
                let text = wanted.map(|object| definition(self.source, schema, object, self.serials));
                self.replace(spots, text)
            }
        }
    }

    fn add(&mut self, schema: &str, object: &Object) -> Result<()> {
        let text = definition(self.source, schema, object, self.serials);
        let path = self.new_file(schema, object)?;
        let page = self.page(&path)?;
        if !page.added.is_empty() {
            page.added.push('\n');
        }
        page.added += &text;
        Ok(())
    }

    /// Puts the text in the place of the first statement, and takes the others away.
    fn replace(&mut self, spots: &[Spot], text: Option<String>) -> Result<()> {
        let mut text = text;
        for spot in spots {
            let page = self.page(&spot.file)?;
            let Some(before) = &page.before else { continue };
            if page.edits.iter().any(|(range, _)| *range == spot.range) {
                continue;
            }
            match text.take() {
                // What ends the statement stays where it is.
                Some(text) => {
                    let text = text.trim_end().trim_end_matches(';').trim_end_matches("\nGO").to_owned();
                    page.edits.push((spot.range.clone(), Some(text)));
                }
                None => {
                    let rest = &before[spot.range.end..];
                    let blank = |text: &str| text.len() - text.trim_start_matches([' ', '\t']).len();
                    let mut end = spot.range.end + blank(rest);
                    end += usize::from(before[end..].starts_with(';'));
                    end += blank(&before[end..]);
                    page.edits.push((spot.range.start..end, None));
                }
            }
        }
        Ok(())
    }

    /// Such as `public/tables/orders.sql`.
    fn new_file(&self, schema: &str, object: &Object) -> Result<PathBuf> {
        let first = self.source.files.iter().find(|path| !path.is_file()).cloned();
        let first = first.or_else(|| Some(self.source.files.first()?.parent()?.to_owned()));
        let folder = first.ok_or_else(|| DbError::query("The data source has no folder"))?;
        let safe = |name: &str| -> String {
            let is_bad = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c);
            let name: String = name.chars().map(|c| if is_bad(c) { '_' } else { c }).collect();
            // Windows does not have files whose names end like this, and `..` is another folder.
            name.trim_end_matches(['.', ' ']).to_owned()
        };
        let kind = match object.kind {
            Kind::Type => "types",
            Kind::Sequence => "sequences",
            Kind::Table => "tables",
            Kind::Function => "functions",
            Kind::Procedure => "procedures",
            Kind::View | Kind::MaterializedView => "views",
        };
        let folder = if self.source.engine == Engine::Sqlite { folder } else { folder.join(safe(schema)) };
        let name = match safe(&object.name) {
            name if name.is_empty() => "_".to_owned(),
            name => name,
        };
        let path = folder.join(kind).join(format!("{name}.sql"));
        // Most systems take `Orders.sql` and `orders.sql` for one file.
        let lower = |path: &Path| path.to_string_lossy().to_lowercase();
        let known = self.files.keys().find(|known| lower(known) == lower(&path));
        Ok(known.cloned().unwrap_or(path))
    }

    fn finish(self) -> Vec<FileChange> {
        let dialect = self.source.engine.dialect();
        let change = |(path, page): (PathBuf, Page)| {
            let mut text = edited(page.before.as_deref().unwrap_or_default(), page.edits);
            if !page.added.is_empty() {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                if !text.trim().is_empty() {
                    text.push('\n');
                }
                text += &page.added;
            }
            let is_empty = split(&text, dialect).is_empty();
            FileChange { path, before: page.before, after: (!is_empty).then_some(text) }
        };
        let changes = self.files.into_iter().map(change);
        changes.filter(|change| change.before != change.after).collect()
    }
}

fn edited(before: &str, mut edits: Vec<(Range<usize>, Option<String>)>) -> String {
    edits.sort_by_key(|(range, _)| range.start);
    // Statements that go away one after the other are one gap.
    let mut joined: Vec<(Range<usize>, Option<String>)> = Vec::with_capacity(edits.len());
    for (range, new) in edits {
        match joined.last_mut() {
            Some((last, None)) if new.is_none() && before[last.end..range.start].trim().is_empty() => {
                last.end = range.end
            }
            _ => joined.push((range, new)),
        }
    }
    let mut text = before.to_owned();
    for (mut range, new) in joined.into_iter().rev() {
        if new.is_none() {
            // Of the empty lines above and below, the larger gap stays.
            let start = &before[..range.start];
            let above = start.len() - start.trim_end_matches('\n').len();
            let below = before[range.end..].len() - before[range.end..].trim_start_matches('\n').len();
            range.end += if above == start.len() { below } else { above.min(below) };
        }
        text.replace_range(range, &new.unwrap_or_default());
    }
    text
}
