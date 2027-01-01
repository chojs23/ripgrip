//! Compares two single tables, views or routines, which can have different names and be in the same schema.
//!
//! The model gets all the names that the other one has, or would have. After that, a comparison of
//! schemas does the rest.

use std::collections::HashSet;

use ripgrip_sql::{Dialect, TokenKind, tsql, unquote};

use crate::{
    DbError, DbObject, Engine, ObjectKind, Result, RoutineKind,
    change::{mssql_text, path},
    compare::{Change, Comparison},
    complete::identifier,
    ddl_files::{kind_of, routine_types},
    structure::{Kind, Object, Part, PartKind, Place, Structure, same_sql, words},
};

impl Comparison {
    /// Both structures have to come from the same kind of database, and both objects have to be tables, views or
    /// routines. `changed` is in the target.
    pub fn of_objects(model: Structure, wanted: &DbObject, target: Structure, changed: &DbObject) -> Result<Self> {
        match changed.kind {
            ObjectKind::Table(kind) if !kind.is_view() => Self::of_tables(model, &wanted.name, target, &changed.name),
            _ => Self::of_definitions(model, wanted, target, changed),
        }
    }

    fn of_definitions(model: Structure, wanted: &DbObject, mut target: Structure, changed: &DbObject) -> Result<Self> {
        let is_moved = model.engine == Engine::SqlServer && model.schema.name != target.schema.name;
        let mut model = if is_moved { model.moved_to(&target.schema.name) } else { model };
        for (structure, name) in [(&mut model, &wanted.name), (&mut target, &changed.name)] {
            let of_object = format!(" on {name}");
            structure.left_out.retain(|left| left.ends_with(&of_object));
        }
        let mut object = object_of(&model, wanted)?.clone();
        let now = object_of(&target, changed)?;
        let (old, new) = (object.name.clone(), now.name.clone());
        let names = Names {
            engine: model.engine,
            schema: model.schema.name.clone(),
            table: [old.clone(), new.clone()],
            others: Vec::new(),
        };
        object.sql = names.in_definition(&object.sql);
        rename_parts(&mut object, now, &names, &Taken::new(&target, &new));
        object.name.clone_from(&new);
        object.arguments.clone_from(&now.arguments);
        model.objects = vec![object];
        model.schema.tables.retain(|table| table.name == old);
        model.schema.tables.iter_mut().for_each(|table| table.name.clone_from(&new));

        let mut comparison = Self::new(model, target);
        comparison.differences.retain(|found| found.change != Change::Drop);
        Ok(comparison)
    }

    /// `target_table` is the one that changes.
    fn of_tables(model: Structure, model_table: &str, mut target: Structure, target_table: &str) -> Result<Self> {
        let is_moved = model.engine == Engine::SqlServer && model.schema.name != target.schema.name;
        let mut model = if is_moved { model.moved_to(&target.schema.name) } else { model };
        for (structure, table) in [(&mut model, model_table), (&mut target, target_table)] {
            let of_table = format!(" on {table}");
            structure.left_out.retain(|left| left.ends_with(&of_table));
        }
        let is_partition =
            |object: &Object| object.parts(PartKind::Options).any(|part| part.sql.contains(" PARTITION OF "));
        let tables = [table_of(&model, model_table)?, table_of(&target, target_table)?];
        if let [true, false] | [false, true] = tables.map(is_partition) {
            // Its columns are those of its parent, so they would all look as if they were missing.
            let partition = tables.into_iter().find(|table| is_partition(table)).expect("one of them is");
            return Err(DbError::query(format!("{} is a partition of another table", partition.name)));
        }
        let model = as_if_named(model, model_table, &target, target_table)?;
        let owned: HashSet<String> =
            sequences_of(&target, target_table).map(|(sequence, _)| sequence.name.clone()).collect();
        let mut comparison = Self::new(model, target);
        // The model has nothing else, so everything else looks as if it had to go.
        comparison.differences.retain(|found| {
            found.change != Change::Drop || found.kind == Kind::Sequence && owned.contains(&found.name)
        });
        Ok(comparison)
    }
}

fn table_of<'a>(structure: &'a Structure, name: &str) -> Result<&'a Object> {
    let found = structure.objects.iter().find(|object| object.kind == Kind::Table && object.name == name);
    found.ok_or_else(|| DbError::query(format!("The table {name} does not exist")))
}

/// Finds a view or a routine. The structure only knows the types of the arguments.
fn object_of<'a>(structure: &'a Structure, object: &DbObject) -> Result<&'a Object> {
    let engine = structure.engine;
    let is_it = |found: &&Object| match &object.kind {
        ObjectKind::Table(kind) => found.name == object.name && found.kind == kind_of(*kind),
        ObjectKind::Routine { kind, arguments } => {
            let kind = match kind {
                RoutineKind::Function => Kind::Function,
                RoutineKind::Procedure => Kind::Procedure,
            };
            found.name == object.name
                && found.kind == kind
                && routine_types(engine, &found.arguments) == routine_types(engine, arguments)
        }
        ObjectKind::Other { .. } => false,
    };
    let found = structure.objects.iter().find(is_it);
    found.ok_or_else(|| DbError::query(format!("{} does not exist", object.name)))
}

/// The sequences that end together with a table, and the columns that they number.
fn sequences_of<'a>(structure: &'a Structure, table: &'a str) -> impl Iterator<Item = (&'a Object, String)> {
    let dialect = structure.engine.dialect();
    structure.objects.iter().filter(|object| object.kind == Kind::Sequence).filter_map(move |sequence| {
        let owner = &sequence.parts(PartKind::Owner).next()?.sql;
        let path: Vec<String> =
            words(owner, dialect).iter().rev().map(|token| unquote(&owner[token.range()])).collect();
        match path.as_slice() {
            [column, dot, owner, ..] if dot == "." && owner == table => Some((sequence, column.clone())),
            _ => None,
        }
    })
}

/// Only this table of the model and its sequences, with the names that they would have as the target.
fn as_if_named(mut model: Structure, old: &str, target: &Structure, new: &str) -> Result<Structure> {
    let engine = model.engine;
    let taken = Taken::new(target, new);
    let known: Vec<(&Object, String)> = sequences_of(target, new).collect();
    let mut names =
        Names { engine, schema: model.schema.name.clone(), table: [old.into(), new.into()], others: vec![] };
    for (sequence, column) in sequences_of(&model, old) {
        let same = known.iter().find(|(_, of)| *of == column).map(|(sequence, _)| sequence.name.clone());
        let name = same.unwrap_or_else(|| taken.free(&names.in_name(&sequence.name), new));
        names.others.push([sequence.name.clone(), name]);
    }
    let owned: HashSet<String> = names.others.iter().map(|[old, _]| old.clone()).collect();
    model.objects.retain(|object| match object.kind {
        Kind::Table => object.name == old,
        kind => kind == Kind::Sequence && owned.contains(&object.name),
    });
    model.schema.tables.retain(|table| table.name == old);
    let now = table_of(target, new)?;

    for sequence in model.objects.iter_mut().filter(|object| object.kind == Kind::Sequence) {
        sequence.sql = names.in_sql(&sequence.sql, PartKind::Owner);
        sequence.parts.iter_mut().for_each(|part| part.sql = names.in_sql(&part.sql, part.kind));
        sequence.name = names.of(&sequence.name);
    }
    let known_table = target.schema.tables.iter().find(|table| table.name == new);
    for table in &mut model.schema.tables {
        table.name = new.into();
        for column in &mut table.columns {
            column.default = column.default.as_deref().map(|sql| names.in_sql(sql, PartKind::Column));
            let Some(default) = column.default_name.clone().filter(|_| column.default_is_named) else { continue };
            let other = known_table.and_then(|table| table.columns.iter().find(|other| other.name == column.name));
            let same = other.filter(|other| other.default_is_named).and_then(|other| other.default_name.clone());
            let name = same.unwrap_or_else(|| taken.free(&names.in_name(&default), new));
            names.others.push([default, name.clone()]);
            column.default_name = Some(name);
        }
    }
    for table in model.objects.iter_mut().filter(|object| object.kind == Kind::Table) {
        table.name = new.into();
        table.sql = names.in_sql(&table.sql, PartKind::Column);
        rename_parts(table, now, &names, &taken);
    }
    Ok(model)
}

/// Gives the parts the names that those of `now` have, or would have.
fn rename_parts(object: &mut Object, now: &Object, names: &Names, taken: &Taken) {
    let (engine, new) = (names.engine, &names.table[1]);
    let mut left: Vec<&Part> = now.parts.iter().collect();
    for part in &mut object.parts {
        let is_text = part.name == part.sql;
        let before = names.in_sql(&part.sql, part.kind);
        part.sql.clone_from(&before);
        if is_text {
            part.name.clone_from(&part.sql);
            continue;
        }
        if !matches!(
            part.kind,
            PartKind::Key | PartKind::Check | PartKind::ForeignKey | PartKind::Index | PartKind::Trigger
        ) {
            continue;
        }
        let with_name = |name: &str| match name == part.name {
            // The name can be a word of the SQL too, as in the `PRIMARY KEY` of MySQL.
            true => before.clone(),
            false => replace_first(&before, &part.name, &identifier(engine, name), engine.dialect()),
        };
        let is_like =
            |other: &&Part| other.kind == part.kind && same_sql(&with_name(&other.name), &other.sql, engine.dialect());
        // The one with the same name first, as there can be two that only differ in it.
        let same = left.iter().position(|other| other.name == part.name && is_like(other));
        let same = same.or_else(|| left.iter().position(is_like));
        let wished = names.in_name(&part.name);
        let has = |name: &str| now.parts.iter().any(|other| (other.kind, other.name.as_str()) == (part.kind, name));
        let name = match same {
            Some(index) => left.remove(index).name.clone(),
            None if has(&part.name) => part.name.clone(),
            None if is_shared(engine, part) && !has(&wished) => taken.free(&wished, new),
            None => wished,
        };
        part.sql = with_name(&name);
        if part.place == Place::Inside {
            object.sql = object.sql.replacen(&before, &part.sql, 1);
        }
        part.name = name;
    }
}

/// Whether two tables of a schema cannot both have a part with this name.
fn is_shared(engine: Engine, part: &Part) -> bool {
    match engine {
        Engine::Postgres => matches!(part.kind, PartKind::Key | PartKind::Index),
        Engine::Sqlite => part.place == Place::Apart,
        Engine::DuckDb => part.kind == PartKind::Index,
        Engine::Mysql => matches!(part.kind, PartKind::ForeignKey | PartKind::Check | PartKind::Trigger),
        Engine::SqlServer => part.kind != PartKind::Index,
        _ => false,
    }
}

/// The names in a schema that a new object cannot get, in small letters.
struct Taken(HashSet<String>);

impl Taken {
    fn new(structure: &Structure, except: &str) -> Self {
        let mut names = HashSet::new();
        for object in &structure.objects {
            names.insert(object.name.to_lowercase());
            if object.name != except {
                names.extend(object.parts.iter().map(|part| part.known_as().to_lowercase()));
            }
        }
        let columns = structure.schema.tables.iter().flat_map(|table| &table.columns);
        names.extend(columns.filter_map(|column| Some(column.default_name.as_ref()?.to_lowercase())));
        Self(names)
    }

    fn free(&self, name: &str, table: &str) -> String {
        let is_free = |name: &String| !self.0.contains(&name.to_lowercase());
        let numbered = (2..).map(|number| format!("{table}_{name}_{number}"));
        let mut names = [name.to_owned(), format!("{table}_{name}")].into_iter().chain(numbered);
        names.find(is_free).expect("one of the numbers is free")
    }
}

/// Old names, each with the new one.
struct Names {
    engine: Engine,
    schema: String,
    table: [String; 2],
    others: Vec<[String; 2]>,
}

impl Names {
    fn of(&self, name: &str) -> String {
        let found = self.others.iter().find(|[old, _]| old == name);
        found.map_or(name, |[_, new]| new).to_owned()
    }

    /// Names of keys and indexes often start with that of their table.
    fn in_name(&self, name: &str) -> String {
        name.replacen(&self.table[0], &self.table[1], 1)
    }

    /// Writes the new name into the head of a view or a routine. What it says about itself further down, as in a
    /// function that calls itself, stays.
    fn in_definition(&self, sql: &str) -> String {
        let [old, new] = &self.table;
        if self.engine == Engine::SqlServer {
            return tsql::with_name(sql, &path(self.engine, &self.schema, new), None);
        }
        let tokens = words(sql, self.engine.dialect());
        let text = |token: &ripgrip_sql::Token| unquote(&sql[token.range()]);
        let is_kind = |token: &ripgrip_sql::Token| {
            ["VIEW", "FUNCTION", "PROCEDURE"].iter().any(|kind| text(token).eq_ignore_ascii_case(kind))
        };
        let behind = tokens.iter().skip_while(|token| !is_kind(token)).skip(1);
        let name = behind.into_iter().find(|token| text(token).eq_ignore_ascii_case(old));
        let mut changed = sql.to_owned();
        if let Some(name) = name {
            changed.replace_range(name.range(), &identifier(self.engine, new));
        }
        changed
    }

    /// Writes the new names into the definition of a part.
    fn in_sql(&self, sql: &str, kind: PartKind) -> String {
        if self.engine == Engine::SqlServer && kind == PartKind::Comment {
            let [old, new] = self.table.each_ref().map(|name| mssql_text(name));
            let renamed =
                |sql: String, what| sql.replacen(&format!(", N'{what}', {old}"), &format!(", N'{what}', {new}"), 1);
            return ["TABLE", "VIEW"].into_iter().fold(sql.to_owned(), renamed);
        }
        let tokens = words(sql, self.engine.dialect());
        let text = |index: usize| tokens.get(index).map_or("", |token| &sql[token.range()]);
        let is = |index: usize, name: &str| unquote(text(index)).eq_ignore_ascii_case(name);
        let [old, new] = &self.table;
        let mut changed = sql.to_owned();
        for (index, token) in tokens.iter().enumerate().rev() {
            let new_text = match token.kind {
                TokenKind::String => self.in_string(text(index)),
                TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Keyword => {
                    let other = self.others.iter().find(|[old, _]| is(index, old));
                    if let Some([_, new]) = other {
                        Some(identifier(self.engine, new))
                    } else {
                        let is_schema = text(index + 1) == "." && is(index, &self.schema) && is(index + 2, old);
                        // A column can have the same name, so the words around it have to tell.
                        let is_table = is(index, old) && !is_schema && names_table(&text, index, kind);
                        is_table.then(|| identifier(self.engine, new))
                    }
                }
                _ => None,
            };
            if let Some(new_text) = new_text {
                changed.replace_range(token.range(), &new_text);
            }
        }
        changed
    }

    /// Sequences stand in a string in `nextval('…')`.
    fn in_string(&self, sql: &str) -> Option<String> {
        let inner = sql.strip_prefix('\'')?.strip_suffix('\'')?;
        self.others.iter().find_map(|[old, new]| {
            let before = inner.strip_suffix(&identifier(self.engine, old))?;
            let is_whole = before.is_empty() || before.ends_with('.');
            is_whole.then(|| format!("'{before}{}'", identifier(self.engine, new)))
        })
    }
}

/// Whether a name stands where a table does, and not a column.
fn names_table<'a>(text: &impl Fn(usize) -> &'a str, index: usize, kind: PartKind) -> bool {
    if text(index + 1) == "." && (index == 0 || text(index - 1) != ".") {
        return true;
    }
    // Back over the schema and the database in front of it.
    let mut first = index;
    while first >= 2 && text(first - 1) == "." {
        first -= 2;
    }
    let Some(before) = first.checked_sub(1).map(text) else { return false };
    let is_one_of = |words: &[&str]| words.iter().any(|word| before.eq_ignore_ascii_case(word));
    is_one_of(&["table", "on", "references", "exists"])
        || kind == PartKind::Trigger && is_one_of(&["from", "join", "into", "update"])
        || kind == PartKind::Comment && is_one_of(&["view"])
        || text(index + 1) == "." && kind != PartKind::Column
}

/// Another name where the old one stands first, which is before any column that is called the same.
fn replace_first(sql: &str, old: &str, new: &str, dialect: Dialect) -> String {
    let mut tokens = words(sql, dialect).into_iter();
    let found = tokens.find(|token| unquote(&sql[token.range()]) == old);
    let mut changed = sql.to_owned();
    if let Some(token) = found {
        changed.replace_range(token.range(), new);
    }
    changed
}
