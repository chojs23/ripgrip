//! Does to a list of objects what the statements would do to a database.

use std::{collections::BTreeSet, ops::Range, path::PathBuf};

use ripgrip_sql::{TokenKind, split, tsql, unquote};

use super::{
    column::{Column, Constraint, column},
    oracle,
    types::type_name,
};
use crate::{
    ColumnInfo, Engine, Table, TableKind,
    change::path,
    complete::identifier,
    copy::string_value,
    design,
    structure::{
        Kind, Object, Part, PartKind, Place, name_inside, take_apart, without_counter, without_definer,
        without_versions,
    },
    words::Words,
};

/// Where a statement is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    pub file: PathBuf,
    pub range: Range<usize>,
}

pub(super) struct Entry {
    pub schema: String,
    pub object: Object,
    /// Of a table or a view. Its keys and indexes only stand in the parts of the object.
    pub table: Option<Table>,
    /// All statements that made it what it is.
    pub spots: Vec<Spot>,
}

pub(super) struct Reader {
    pub engine: Engine,
    /// The schema of names without one.
    pub home: String,
    /// The same, after a statement such as `USE shop`.
    current: String,
    pub schemas: BTreeSet<String>,
    pub entries: Vec<Entry>,
    /// The schema, and what has no place in a [`Structure`](crate::structure::Structure), such as `policy own on orders`.
    pub left_out: Vec<(String, String)>,
    spot: Spot,
}

type Path = (String, String);

impl Reader {
    pub fn new(engine: Engine, home: &str) -> Self {
        Self {
            engine,
            home: home.to_owned(),
            current: home.to_owned(),
            schemas: BTreeSet::from([home.to_owned()]),
            entries: Vec::new(),
            left_out: Vec::new(),
            spot: Spot { file: PathBuf::new(), range: 0..0 },
        }
    }

    pub fn file(&mut self, file: PathBuf, text: &str) {
        self.current.clone_from(&self.home);
        let text = if self.engine.is_postgres_like() { without_client_lines(text) } else { text.to_owned() };
        for statement in split(&text, self.engine.dialect()) {
            self.spot = Spot { file: file.clone(), range: statement.range.clone() };
            let sql = &text[statement.range];
            match self.engine {
                Engine::Mysql => self.statement(&without_definer(without_versions(sql).trim())),
                _ => self.statement(sql),
            }
        }
    }

    fn statement(&mut self, sql: &str) {
        let mut words = Words::new(self.engine, sql);
        if words.take("CREATE") {
            self.create(words);
        } else if words.take("ALTER") {
            self.alter(words);
        } else if words.take("DROP") {
            self.drop(words);
        } else if words.take("COMMENT ON") {
            self.comment(words);
        } else if words.take("RENAME TABLE") {
            while let Some(old) = self.path(&mut words) {
                words.take("TO");
                if let Some(new) = self.path(&mut words) {
                    self.rename(&old, new);
                }
                words.take(",");
            }
        } else if words.take("USE") || words.take("SET SEARCH_PATH TO") || words.take("SET SEARCH_PATH =") {
            if let Some(schema) = words.name().filter(|_| self.engine != Engine::SqlServer) {
                self.current = schema;
            }
        } else if words.take("RENAME") {
            let old = self.path(&mut words);
            words.take("TO");
            if let Some((old, new)) = old.zip(words.name()) {
                let new = (old.0.clone(), new);
                self.rename(&old, new);
            }
        } else if words.take("RESET SEARCH_PATH") {
            self.current.clone_from(&self.home);
        } else if words.take("EXEC") || words.take("EXECUTE") {
            self.describe(words);
        }
    }

    fn path(&self, words: &mut Words) -> Option<Path> {
        let (schema, name) = words.path()?;
        Some((schema.unwrap_or_else(|| self.current.clone()), name))
    }

    fn same_name(&self, a: &str, b: &str) -> bool {
        same_name(self.engine, a, b)
    }

    fn position(&self, (schema, name): &Path, wanted: impl Fn(Kind) -> bool) -> Option<usize> {
        self.entries.iter().position(|entry| {
            wanted(entry.object.kind)
                && self.same_name(&entry.schema, schema)
                && self.same_name(&entry.object.name, name)
        })
    }

    /// The table or the view, as one that the current statement changes.
    fn touch(&mut self, path: &Path) -> Option<&mut Entry> {
        let index = self.position(path, |kind| kind == Kind::Table || kind.is_view())?;
        let entry = &mut self.entries[index];
        entry.spots.push(self.spot.clone());
        Some(entry)
    }

    fn add(&mut self, (schema, name): Path, kind: Kind, sql: String) -> &mut Entry {
        self.add_routine((schema, name), kind, String::new(), sql)
    }

    /// Takes the place of one with the same name.
    fn add_routine(&mut self, (schema, name): Path, kind: Kind, arguments: String, sql: String) -> &mut Entry {
        self.schemas.insert(schema.clone());
        let engine = self.engine;
        let is_same = |entry: &Entry| {
            entry.object.kind == kind
                && entry.object.arguments == arguments
                && same_name(engine, &entry.schema, &schema)
                && same_name(engine, &entry.object.name, &name)
        };
        self.entries.retain(|entry| !is_same(entry));
        let object = Object { kind, name, arguments, sql, parts: Vec::new() };
        self.entries.push(Entry { schema, object, table: None, spots: vec![self.spot.clone()] });
        self.entries.last_mut().expect("just pushed")
    }

    // ------------------------------------------------------------------------
    // CREATE
    // ------------------------------------------------------------------------

    fn create(&mut self, mut words: Words) {
        words.skip(&["OR REPLACE", "OR ALTER"]);
        if words.take("ALGORITHM =") {
            words.at += 1;
        }
        words.skip(&["SQL SECURITY DEFINER", "SQL SECURITY INVOKER"]);
        if self.engine == Engine::Oracle {
            words.skip(&["NO FORCE", "FORCE", "EDITIONABLE", "NONEDITIONABLE"]);
            if words.take("GLOBAL TEMPORARY TABLE") {
                words.skip(&["IF NOT EXISTS"]);
                self.create_table(words, "GLOBAL TEMPORARY TABLE");
                return;
            }
            // Each user is a schema.
            if words.take("USER") {
                self.schemas.extend(words.name());
                return;
            }
            for what in ["PACKAGE BODY", "PACKAGE", "TYPE BODY"] {
                if words.take(what) {
                    if let Some((schema, name)) = self.path(&mut words) {
                        self.left_out.push((schema, format!("{} {name}", what.to_lowercase())));
                    }
                    return;
                }
            }
        }
        // Nothing of these stays in the database.
        if ["TEMP", "TEMPORARY", "GLOBAL TEMPORARY", "LOCAL TEMPORARY"].iter().any(|word| words.take(word)) {
            return;
        }
        let guard = ["IF NOT EXISTS"];
        if words.take("SCHEMA") || words.take("DATABASE") {
            words.skip(&guard);
            words.take("AUTHORIZATION");
            // A file for SQL Server can start with the database that holds everything else.
            let is_schema = self.engine != Engine::SqlServer || words.sql.to_uppercase().contains("SCHEMA");
            self.schemas.extend(words.name().filter(|_| is_schema));
            return;
        }
        for (start, what) in
            [("TABLE", "TABLE"), ("UNLOGGED TABLE", "UNLOGGED TABLE"), ("FOREIGN TABLE", "FOREIGN TABLE")]
        {
            if words.take(start) {
                words.skip(&guard);
                self.create_table(words, what);
                return;
            }
        }
        if (0..5).any(|ahead| words.is_at(words.at + ahead, "INDEX")) && !words.is_at(words.at, "TYPE") {
            self.create_index(words);
            return;
        }
        let views =
            [("VIEW", Kind::View), ("MATERIALIZED VIEW", Kind::MaterializedView), ("RECURSIVE VIEW", Kind::View)];
        for (start, kind) in views {
            if words.take(start) {
                words.skip(&guard);
                self.create_view(words, kind);
                return;
            }
        }
        for start in ["TYPE", "DOMAIN"] {
            if words.take(start) {
                words.skip(&guard);
                let Some(path) = self.path(&mut words) else { return };
                let sql = format!("CREATE {start} {} {}", self.name(&path), words.rest());
                self.add(path, Kind::Type, sql);
                return;
            }
        }
        if words.take("SEQUENCE") {
            words.skip(&guard);
            let Some(path) = self.path(&mut words) else { return };
            let options = words.take_until(&["OWNED BY"]);
            let sql = format!("CREATE SEQUENCE {} {options}", self.name(&path)).trim_end().to_owned();
            let owner = words.take("OWNED BY").then(|| words.rest().to_owned());
            self.add(path.clone(), Kind::Sequence, sql);
            self.own(&path, owner);
            return;
        }
        for (start, kind) in [("FUNCTION", Kind::Function), ("PROCEDURE", Kind::Procedure), ("PROC", Kind::Procedure)] {
            if words.take(start) {
                words.skip(&guard);
                self.create_routine(words, kind);
                return;
            }
        }
        if words.take("TRIGGER") || words.take("CONSTRAINT TRIGGER") {
            words.skip(&guard);
            self.create_trigger(words);
            return;
        }
        // What the explorer and a comparison do not know from a server either.
        for what in ["RULE", "POLICY", "EVENT", "STATISTICS", "SYNONYM", "AGGREGATE", "OPERATOR"] {
            if words.take(what) {
                words.skip(&guard);
                if let Some((schema, name)) = self.path(&mut words) {
                    self.left_out.push((schema, format!("{} {name}", what.to_lowercase())));
                }
                return;
            }
        }
    }

    /// The name as a definition of this engine has it.
    fn name(&self, (schema, name): &Path) -> String {
        name_inside(self.engine, schema, name)
    }

    fn create_table(&mut self, mut words: Words, what: &str) {
        let Some(path) = self.path(&mut words) else { return };
        // `#name` is only there for one session.
        if path.1.starts_with('#') {
            return;
        }
        let kind = if what == "FOREIGN TABLE" { TableKind::ForeignTable } else { TableKind::Table };
        let table = Table::new(&path.1, kind);
        let mut entry = Entry {
            schema: path.0.clone(),
            object: Object {
                kind: Kind::Table,
                name: path.1.clone(),
                arguments: String::new(),
                sql: String::new(),
                parts: Vec::new(),
            },
            table: Some(table),
            spots: vec![self.spot.clone()],
        };
        let (mut clauses, mut options) = (Vec::new(), words.rest());
        if words.take("LIKE") || words.take("PARTITION OF") {
            let is_partition = options.to_uppercase().starts_with("PARTITION");
            if let Some(index) = self.path(&mut words).and_then(|from| self.position(&from, |kind| kind == Kind::Table))
            {
                let from = &self.entries[index];
                let columns = from.table.as_ref().map(|table| table.columns.clone()).unwrap_or_default();
                entry.table.as_mut().expect("just made").columns = columns;
                if !is_partition {
                    entry.object.parts.clone_from(&from.object.parts);
                    options = "";
                }
            }
        } else if words.word(words.at) == "("
            && let Some((found, rest)) = take_apart(options, self.engine.dialect())
        {
            (clauses, options) = (found, rest);
        }
        let mut sequences = Vec::new();
        for clause in clauses {
            sequences.extend(self.add_clause(&mut entry, clause));
        }
        let options = match self.engine {
            Engine::Oracle => {
                let mut words = Words::new(self.engine, options);
                let of = if words.take("OF") { words.path() } else { None };
                let of = of.map(|(schema, name)| {
                    let schema = schema.filter(|schema| *schema != path.0);
                    let schema = schema.map(|schema| format!("{}.", identifier(self.engine, &schema)));
                    format!("OF {}{} ", schema.unwrap_or_default(), identifier(self.engine, &name))
                });
                let plain = oracle::table_options(words.rest());
                let is_told = what != "GLOBAL TEMPORARY TABLE" || plain.contains("ON COMMIT");
                let usual = if is_told { "" } else { "ON COMMIT DELETE ROWS " };
                if words.has("PARTITION BY") {
                    self.left_out.push((path.0.clone(), format!("partitions of {}", path.1)));
                }
                format!("{}{usual}{plain}", of.unwrap_or_default()).trim_end().to_owned()
            }
            Engine::Postgres | Engine::Redshift if options.is_empty() => what.to_owned(),
            Engine::Postgres | Engine::Redshift => format!("{what} {options}"),
            Engine::Mysql => without_counter(options).0,
            // Its structure does not say how a table is stored.
            Engine::SqlServer => String::new(),
            _ => options.to_owned(),
        };
        if self.engine != Engine::SqlServer && (self.engine != Engine::Oracle || !options.is_empty()) {
            entry.object.parts.push(Part::new(PartKind::Options, "", options, Place::Inside));
        }
        if self.engine == Engine::Mysql
            && let Some(comment) = table_comment(&entry.object)
        {
            entry.table.as_mut().expect("just made").comment = Some(comment);
        }
        let is_same = |old: &Entry| old.object.kind == Kind::Table && old.schema == path.0 && old.object.name == path.1;
        self.entries.retain(|old| !is_same(old));
        self.schemas.insert(path.0);
        self.entries.push(entry);
        for (sequence, sql, owner) in sequences {
            self.add(sequence.clone(), Kind::Sequence, sql);
            self.own(&sequence, Some(owner));
        }
    }

    /// Adds a column or a constraint. The answer is a sequence that comes along with it: its path, its SQL and its
    /// owner.
    fn add_clause(&self, entry: &mut Entry, clause: &str) -> Option<(Path, String, String)> {
        let words = Words::new(self.engine, clause);
        let is_name = words.tokens.first().is_none_or(|token| token.kind == TokenKind::QuotedIdent);
        let first = words.word(0).to_uppercase();
        // These only tell the server how to find and check rows. There is nothing to show for them.
        let is_hint = ["INDEX", "PROJECTION", "CONSTRAINT", "STATISTICS"].contains(&first.as_str());
        if self.engine == Engine::ClickHouse && !is_name && is_hint {
            return None;
        }
        let is_constraint = match first.as_str() {
            _ if is_name => false,
            "CONSTRAINT" | "PRIMARY" | "UNIQUE" | "CHECK" | "FOREIGN" | "EXCLUDE" | "LIKE" | "PERIOD" => true,
            "KEY" | "FULLTEXT" | "SPATIAL" => self.engine == Engine::Mysql,
            "INDEX" => matches!(self.engine, Engine::Mysql | Engine::SqlServer | Engine::Cockroach),
            "FAMILY" | "INVERTED" => self.engine == Engine::Cockroach,
            _ => false,
        };
        if is_constraint {
            self.add_constraint(entry, clause);
            return None;
        }
        let Column { mut info, mut sql, constraints, is_serial, says_null, .. } = column(self.engine, clause)?;
        // A type of its own can say it for all its columns.
        let of_type = |entry: &&Entry| entry.object.kind == Kind::Type && info.type_name.ends_with(&entry.object.name);
        if self.engine == Engine::SqlServer
            && !says_null
            && let Some(known) = self.entries.iter().find(of_type)
        {
            info.not_null |= known.object.sql.to_uppercase().trim_end().ends_with("NOT NULL");
        }
        let mut sequence = None;
        if is_serial && self.engine == Engine::Cockroach {
            info.default = Some("unique_rowid()".into());
            sql = design::definition(self.engine, &info);
        } else if is_serial {
            let name = format!("{}_{}_seq", entry.object.name, info.name);
            let quoted = identifier(self.engine, &name);
            info.default = Some(format!("nextval('{quoted}'::regclass)"));
            sql = design::definition(self.engine, &info);
            let owner = format!(
                "{}.{}.{}",
                identifier(self.engine, &entry.schema),
                identifier(self.engine, &entry.object.name),
                identifier(self.engine, &info.name)
            );
            let sql = format!("CREATE SEQUENCE {quoted} AS {}", info.type_name);
            sequence = Some(((entry.schema.clone(), name), sql, owner));
        }
        let column = info.name.clone();
        entry.object.parts.push(Part::new(PartKind::Column, column.clone(), sql, Place::Inside));
        if let Some(table) = &mut entry.table {
            table.columns.push(info);
        }
        for Constraint { name, sql, .. } in constraints {
            let name = name.map(|name| format!("CONSTRAINT {} ", identifier(self.engine, &name))).unwrap_or_default();
            self.add_constraint(entry, &format!("{name}{sql}"));
        }
        sequence
    }

    fn add_constraint(&self, entry: &mut Entry, clause: &str) {
        let engine = self.engine;
        let mut words = Words::new(engine, clause);
        let given = if words.take("CONSTRAINT") { words.name() } else { None };
        let mut rest = words.rest().to_owned();
        if engine == Engine::Oracle {
            rest = oracle::rule(&rest);
        }
        let adds_rules = matches!(engine, Engine::SqlServer | Engine::Oracle);
        let (kind, place) = match words.word(words.at).to_uppercase().as_str() {
            "PRIMARY" => (PartKind::Key, Place::Inside),
            "FOREIGN" => (PartKind::ForeignKey, Place::Added),
            "CHECK" if adds_rules => (PartKind::Check, Place::Added),
            "CHECK" => (PartKind::Check, Place::Inside),
            "UNIQUE" | "KEY" | "INDEX" | "FULLTEXT" | "SPATIAL" if engine == Engine::Mysql => {
                self.add_mysql_index(entry, words, given);
                return;
            }
            "UNIQUE" if adds_rules => (PartKind::Key, Place::Added),
            "UNIQUE" | "INDEX" | "INVERTED" if engine == Engine::Cockroach => {
                let what = if words.take("UNIQUE") { "UNIQUE INDEX" } else { "INDEX" };
                let what = if words.take("INVERTED") { "INVERTED INDEX" } else { what };
                words.take("INDEX");
                let given = given.or_else(|| words.name());
                self.add_index(entry, what, given, words.rest());
                return;
            }
            "UNIQUE" | "EXCLUDE" => (PartKind::Key, Place::Inside),
            "INDEX" => {
                words.take("INDEX");
                let given = words.name();
                self.add_index(entry, "INDEX", given, words.rest());
                return;
            }
            // `LIKE`, `PERIOD FOR`, `FAMILY`
            _ => return,
        };
        let columns = || entry.table.iter().flat_map(|table| &table.columns);
        if kind == PartKind::ForeignKey
            && let Some((columns, (schema, table), targets, rules)) = foreign_key(engine, &rest, &entry.schema)
        {
            // Only PostgreSQL and MySQL leave out their own schema.
            let is_own = engine != Engine::SqlServer && self.same_name(&schema, &entry.schema);
            let target = if is_own { identifier(engine, &table) } else { path(engine, &schema, &table) };
            let list =
                |names: &[String]| names.iter().map(|name| identifier(engine, name)).collect::<Vec<_>>().join(", ");
            let targets = if targets.is_empty() { String::new() } else { format!(" ({})", list(&targets)) };
            rest =
                format!("FOREIGN KEY ({}) REFERENCES {target}{targets} {rules}", list(&columns)).trim_end().to_owned();
        }
        // The column names in it, for the name that the server makes up.
        let named: Vec<String> = {
            let words = Words::new(engine, rest.split(" REFERENCES ").next().unwrap_or_default());
            let is_in = |info: &&ColumnInfo| {
                (0..words.tokens.len()).any(|at| self.same_name(&unquote(words.word(at)), &info.name))
            };
            columns().filter(is_in).map(|info| info.name.clone()).collect()
        };
        if kind == PartKind::Key
            && rest.to_uppercase().starts_with("PRIMARY")
            && !rest.ends_with(" DISABLE")
            && let Some(table) = &mut entry.table
        {
            for info in table.columns.iter_mut().filter(|info| named.contains(&info.name)) {
                (info.primary_key, info.not_null) = (true, true);
            }
        }
        if adds_rules && given.is_none() {
            let made_up = Some(made_up_name(&entry.object, kind, &rest, &named));
            entry.object.parts.push(Part { made_up_name: made_up, ..Part::new(kind, rest.clone(), rest, place) });
            return;
        }
        let is_primary = rest.to_uppercase().starts_with("PRIMARY");
        if engine == Engine::Mysql && is_primary {
            entry.object.parts.push(Part::new(kind, "PRIMARY", rest, place));
            return;
        }
        // An export of Oracle also has the index that the server makes for the key.
        if engine == Engine::Oracle && kind == PartKind::Key {
            entry.object.parts.retain(|part| part.kind != PartKind::Index || Some(&part.name) != given.as_ref());
        }
        let is_made_up = given.is_none();
        let name = given.unwrap_or_else(|| match engine {
            Engine::Mysql => {
                let what = if kind == PartKind::Check { "chk" } else { "ibfk" };
                format!("{}_{what}_{}", entry.object.name, entry.object.parts(kind).count() + 1)
            }
            _ => made_up_name(&entry.object, kind, &rest, &named),
        });
        let sql = format!("CONSTRAINT {} {rest}", identifier(engine, &name));
        let made_up_name = is_made_up.then(|| name.clone());
        entry.object.parts.push(Part { made_up_name, ..Part::new(kind, name, sql, place) });
    }

    /// The server writes each of them as `UNIQUE KEY name (columns)`, in the table itself.
    fn add_mysql_index(&self, entry: &mut Entry, mut words: Words, given: Option<String>) {
        let kind = ["UNIQUE", "FULLTEXT", "SPATIAL"].into_iter().find(|kind| words.take(kind));
        words.skip(&["KEY", "INDEX"]);
        let name = if words.word(words.at) == "(" { None } else { words.name() };
        let method = if words.take("USING") { words.name() } else { None };
        let Some(columns) = words.take_group() else { return };
        let first = Words::new(self.engine, columns).tokens.get(1).map(|token| unquote(&columns[token.range()]));
        let name = name.or(given).or(first).unwrap_or_default();
        let kind = kind.map(|kind| format!("{kind} ")).unwrap_or_default();
        let method = method.map(|method| format!(" USING {method}")).unwrap_or_default();
        let sql = format!("{kind}KEY {} {columns}{method} {}", identifier(self.engine, &name), words.rest());
        entry.object.parts.push(Part::new(PartKind::Index, name, sql.trim_end(), Place::Inside));
    }

    fn create_index(&mut self, mut words: Words) {
        let engine = self.engine;
        let start = words.at;
        while !words.take("INDEX") {
            words.at += 1;
        }
        let kind = words.text(start..words.at).to_uppercase();
        words.skip(&["CONCURRENTLY", "IF NOT EXISTS", "ASYNC"]);
        let name = if words.is_at(words.at, "ON") { None } else { words.path().map(|(_, name)| name) };
        words.take("ON");
        words.take("ONLY");
        let Some(path) = self.path(&mut words) else { return };
        let rest = if engine == Engine::Oracle { oracle::index(words.rest()) } else { words.rest().to_owned() };
        let Some(index) = self.position(&path, |kind| kind == Kind::Table || kind.is_view()) else { return };
        let is_of_key = |part: &Part| part.kind == PartKind::Key && Some(&part.name) == name.as_ref();
        if engine == Engine::Oracle && self.entries[index].object.parts.iter().any(is_of_key) {
            return;
        }
        let mut entry = self.entries.remove(index);
        entry.spots.push(self.spot.clone());
        if engine == Engine::Mysql {
            let what = kind.replace("INDEX", "KEY");
            let sql = format!("{what} {} {rest}", identifier(engine, &name.clone().unwrap_or_default()));
            entry.object.parts.push(Part::new(PartKind::Index, name.unwrap_or_default(), sql, Place::Inside));
        } else {
            self.add_index(&mut entry, &kind, name, &rest);
        }
        self.entries.insert(index, entry);
    }

    /// `what` is all between `CREATE` and the name, and `rest` starts with the columns or the method.
    fn add_index(&self, entry: &mut Entry, what: &str, name: Option<String>, rest: &str) {
        let engine = self.engine;
        let table = self.name(&(entry.schema.clone(), entry.object.name.clone()));
        let name = name.unwrap_or_else(|| {
            let mut words = Words::new(engine, rest);
            words.take_until(&["("]);
            let names = |group: &str| {
                let words = Words::new(engine, group);
                let columns: Vec<&str> =
                    entry.table.iter().flat_map(|table| &table.columns).map(|info| info.name.as_str()).collect();
                let is_word = |at: &usize| words.tokens[*at].kind != TokenKind::Punct;
                let names = (0..words.tokens.len()).filter(is_word).map(|at| unquote(words.word(at)));
                // Those of a view are only known at the end.
                names.filter(|name| columns.is_empty() || columns.contains(&name.as_str())).collect::<Vec<_>>()
            };
            let columns = words.take_group().map(names).unwrap_or_default();
            // CockroachDB makes a unique constraint an index with the name of one.
            let end = if engine == Engine::Cockroach && what.starts_with("UNIQUE") { "key" } else { "idx" };
            let name = format!("{}_{}_{end}", entry.object.name, columns.join("_"));
            let is_taken = |name: &String| entry.object.parts.iter().any(|part| part.name == *name);
            let mut names = std::iter::once(name.clone()).chain((1..).map(|number| format!("{name}{number}")));
            names.find(|name| !is_taken(name)).unwrap_or(name)
        });
        let sql = format!("CREATE {what} {} ON {table} {rest}", identifier(engine, &name));
        entry.object.parts.retain(|part| part.kind != PartKind::Index || part.name != name);
        entry.object.parts.push(Part::new(PartKind::Index, name, sql, Place::Apart));
    }

    fn create_view(&mut self, mut words: Words, kind: Kind) {
        let Some(path) = self.path(&mut words) else { return };
        let what = kind.label().to_uppercase();
        let sql = match self.engine {
            Engine::SqlServer => tsql::with_name(words.sql, &self.name(&path), None),
            Engine::Oracle if kind == Kind::MaterializedView => {
                format!("CREATE {what} {}{}", self.name(&path), oracle::materialized_view(words.rest()))
            }
            Engine::Oracle => format!("CREATE {what} {} {}", self.name(&path), oracle::view(words.rest())),
            _ => format!("CREATE {what} {} {}", self.name(&path), words.rest()),
        };
        let what = if kind == Kind::View { TableKind::View } else { TableKind::MaterializedView };
        let table = Table::new(&path.1, what);
        self.add(path, kind, sql).table = Some(table);
    }

    fn create_routine(&mut self, mut words: Words, kind: Kind) {
        let Some(path) = self.path(&mut words) else { return };
        let (sql, arguments) = match self.engine {
            Engine::SqlServer => (tsql::with_name(words.sql, &self.name(&path), None), String::new()),
            Engine::Mysql => {
                (format!("CREATE {} {}{}", kind.label().to_uppercase(), self.name(&path), words.rest()), String::new())
            }
            // There is only one with each name.
            Engine::Oracle => {
                let (what, rest) = (kind.label().to_uppercase(), words.rest());
                let gap = if rest.starts_with('(') { "" } else { " " };
                (format!("CREATE OR REPLACE {what} {}{gap}{rest}", self.name(&path)), String::new())
            }
            _ => {
                let rest = words.rest();
                let types = argument_types(self.engine, words.take_group().unwrap_or_default());
                let sql = format!("CREATE OR REPLACE {} {}{rest}", kind.label().to_uppercase(), self.name(&path));
                (sql, types)
            }
        };
        self.add_routine(path, kind, arguments, sql);
    }

    fn create_trigger(&mut self, mut words: Words) {
        let engine = self.engine;
        let Some((_, name)) = words.path() else { return };
        let start = words.at;
        words.take_until(&["ON"]);
        let when = words.text(start..words.at).to_owned();
        words.take("ON");
        let Some(path) = self.path(&mut words) else { return };
        let table = self.name(&path);
        let sql = match engine {
            Engine::SqlServer => tsql::with_name(words.sql, &crate::change::path(engine, &path.0, &name), Some(&table)),
            _ => {
                let rest = words.rest();
                let start = match engine {
                    Engine::Oracle => "CREATE OR REPLACE TRIGGER",
                    _ if words.is_at(1, "CONSTRAINT") => "CREATE CONSTRAINT TRIGGER",
                    _ => "CREATE TRIGGER",
                };
                format!("{start} {} {when} ON {table} {rest}", identifier(engine, &name))
            }
        };
        let Some(entry) = self.touch(&path) else { return };
        entry.object.parts.retain(|part| part.kind != PartKind::Trigger || part.name != name);
        entry.object.parts.push(Part::new(PartKind::Trigger, name, sql, Place::Apart));
    }

    /// `owner` is `schema.table.column`, or `NONE`.
    fn own(&mut self, sequence: &Path, owner: Option<String>) {
        let Some(owner) = owner else { return };
        let mut words = Words::new(self.engine, &owner);
        let Some(names) = words.table() else { return };
        let Some(index) = self.position(sequence, |kind| kind == Kind::Sequence) else { return };
        let entry = &mut self.entries[index];
        entry.object.parts.retain(|part| part.kind != PartKind::Owner);
        if let [.., table, column] = &names.0[..] {
            let of = |name: &str| identifier(self.engine, name);
            let sql = format!("ALTER SEQUENCE {} OWNED BY {}.{}", of(&sequence.1), of(table), of(column));
            entry.object.parts.push(Part::new(PartKind::Owner, "", sql, Place::Apart));
        }
    }

    // ------------------------------------------------------------------------
    // ALTER
    // ------------------------------------------------------------------------

    fn alter(&mut self, mut words: Words) {
        if words.take("SESSION SET CURRENT_SCHEMA =") {
            self.current = words.name().unwrap_or_else(|| self.home.clone());
            return;
        }
        words.take("FOREIGN");
        if words.take("TABLE") {
            words.skip(&["IF EXISTS", "ONLY"]);
            let Some(path) = self.path(&mut words) else { return };
            words.take("*");
            self.alter_table(path, words);
            return;
        }
        for (start, kind) in [
            ("VIEW", Kind::View),
            ("FUNCTION", Kind::Function),
            ("PROCEDURE", Kind::Procedure),
            ("PROC", Kind::Procedure),
        ] {
            if self.engine == Engine::SqlServer && words.take(start) {
                // The same as making it again, but for its name in the text.
                let sql = words.sql.trim_start();
                let sql = format!("CREATE{}", &sql["ALTER".len().min(sql.len())..]);
                let mut words = Words::new(self.engine, &sql);
                words.at = 1 + start.split(' ').count();
                if kind == Kind::View {
                    self.create_view(words, kind)
                } else {
                    self.create_routine(words, kind)
                }
                return;
            }
        }
        for (start, kind) in [("SEQUENCE", Kind::Sequence), ("TYPE", Kind::Type), ("DOMAIN", Kind::Type)] {
            if !words.take(start) {
                continue;
            }
            words.skip(&["IF EXISTS"]);
            let Some(path) = self.path(&mut words) else { return };
            if words.take("OWNED BY") {
                if let Some(index) = self.position(&path, |found| found == Kind::Sequence) {
                    self.entries[index].spots.push(self.spot.clone());
                }
                self.own(&path, Some(words.rest().to_owned()));
            } else if words.take("RENAME TO") {
                self.rename_other(&path, kind, words.name());
            } else if words.take("ADD VALUE") {
                words.skip(&["IF NOT EXISTS"]);
                self.add_value(&path, &mut words);
            }
            return;
        }
        if words.take("INDEX") {
            words.skip(&["IF EXISTS"]);
            let Some((_, old)) = self.path(&mut words) else { return };
            let new = words.take("RENAME TO").then(|| words.name()).flatten();
            let Some(new) = new else { return };
            let engine = self.engine;
            for entry in &mut self.entries {
                let parts = entry.object.parts.iter_mut();
                for part in parts.filter(|part| part.kind == PartKind::Index && part.name == old) {
                    part.sql = with_name(engine, &part.sql, &old, &new);
                    part.name.clone_from(&new);
                    entry.spots.push(self.spot.clone());
                }
            }
        }
    }

    fn alter_table(&mut self, table: Path, mut words: Words) {
        // SQL Server says it in front of the constraint.
        words.skip(&["WITH CHECK", "WITH NOCHECK"]);
        let mut table = table;
        let mut verb = String::new();
        for part in words.parts() {
            let mut part = part;
            // `ADD a int, b int` of SQL Server only says it once.
            let goes_on = self.engine == Engine::SqlServer && verb == "ADD" && !part.is_at(0, "DROP");
            if !goes_on || part.is_at(0, "ADD") {
                verb = part.word(0).to_uppercase();
                part.at = 1;
            }
            self.alter_part(&mut table, &verb, part);
        }
    }

    fn alter_part(&mut self, path: &mut Path, verb: &str, mut words: Words) {
        let engine = self.engine;
        match verb {
            "ADD" => self.add_to_table(path, words),
            "DROP" => {
                let Some(entry) = self.touch(path) else { return };
                // `DROP (a, b)` of Oracle
                match words.take_inside() {
                    Some(names) => {
                        for mut name in Words::new(engine, names).parts() {
                            drop_from_table(engine, entry, &mut name);
                        }
                    }
                    None => drop_from_table(engine, entry, &mut words),
                }
            }
            "MODIFY" if engine == Engine::Oracle => {
                let clauses = words.take_inside().unwrap_or(words.rest());
                let clauses = Words::new(engine, clauses).parts();
                let Some(entry) = self.touch(path) else { return };
                let rules: Vec<String> = clauses.iter().flat_map(|clause| modify_column(entry, clause)).collect();
                let Some(index) = self.position(path, |kind| kind == Kind::Table) else { return };
                let mut entry = self.entries.remove(index);
                rules.iter().for_each(|rule| self.add_constraint(&mut entry, rule));
                self.entries.insert(index, entry);
            }
            "ALTER" => {
                words.take("COLUMN");
                let Some(name) = words.name() else { return };
                let Some(entry) = self.touch(path) else { return };
                alter_column(engine, entry, &name, &mut words);
            }
            "MODIFY" | "CHANGE" => {
                words.take("COLUMN");
                let old = if verb == "CHANGE" { words.name() } else { None };
                let clause = words.take_until(&["FIRST", "AFTER"]);
                let place = if words.take("FIRST") { Some(None) } else { words.take("AFTER").then(|| words.name()) };
                let Some(Column { info, sql, .. }) = column(engine, clause) else { return };
                let old = old.unwrap_or_else(|| info.name.clone());
                if !old.eq_ignore_ascii_case(&info.name) {
                    self.rename_column(path, &old, &info.name);
                }
                let Some(entry) = self.touch(path) else { return };
                set_column(entry, info, sql);
                if let Some(after) = place {
                    move_column(entry, clause, engine, after.as_deref());
                }
            }
            "RENAME" => {
                if words.take("TO") || words.take("AS") {
                    let Some(new) = self.path(&mut words) else { return };
                    // Without a schema, it stays in its own.
                    let new = (path.0.clone(), new.1);
                    self.rename(path, new.clone());
                    *path = new;
                } else if words.take("CONSTRAINT") || words.take("INDEX") || words.take("KEY") {
                    let (old, _, new) = (words.name(), words.take("TO"), words.name());
                    let (Some(old), Some(new)) = (old, new) else { return };
                    let Some(entry) = self.touch(path) else { return };
                    for part in
                        entry.object.parts.iter_mut().filter(|part| part.kind != PartKind::Column && part.name == old)
                    {
                        part.sql = with_name(engine, &part.sql, &old, &new);
                        part.name.clone_from(&new);
                    }
                } else {
                    words.take("COLUMN");
                    let (old, _, new) = (words.name(), words.take("TO"), words.name());
                    let (Some(old), Some(new)) = (old, new) else { return };
                    self.touch(path);
                    self.rename_column(path, &old, &new);
                }
            }
            "SET" if words.take("SCHEMA") => {
                let Some(schema) = words.name() else { return };
                if let Some(entry) = self.touch(path) {
                    entry.schema.clone_from(&schema);
                    self.schemas.insert(schema.clone());
                    path.0 = schema;
                }
            }
            "ATTACH" => {
                words.take("PARTITION");
                let (parent, Some(child)) = (path.clone(), self.path(&mut words)) else { return };
                let bound = words.rest().to_owned();
                let parent = identifier(engine, &parent.1);
                let Some(entry) = self.touch(&child) else { return };
                if let Some(part) = entry.object.parts.iter_mut().find(|part| part.kind == PartKind::Options) {
                    part.sql = format!("TABLE PARTITION OF {parent} {bound}");
                }
            }
            _ => {}
        }
    }

    fn add_to_table(&mut self, path: &Path, mut words: Words) {
        let is_column = words.take("COLUMN");
        words.skip(&["IF NOT EXISTS"]);
        let Some(index) = self.position(path, |kind| kind == Kind::Table) else { return };
        let mut entry = self.entries.remove(index);
        entry.spots.push(self.spot.clone());
        // `ADD (a int, b int)` of MySQL.
        let clauses: Vec<String> = match words.take_inside() {
            Some(clauses) => {
                let mut inner = Words::new(self.engine, clauses);
                inner.at = 0;
                inner.parts().iter().map(|part| part.rest().to_owned()).collect()
            }
            None => {
                let has_place = is_column && matches!(self.engine, Engine::Mysql | Engine::ClickHouse);
                let ends: &[&str] = if has_place { &["FIRST", "AFTER"] } else { &[] };
                vec![words.take_until(ends).to_owned()]
            }
        };
        let sequences: Vec<_> = clauses.iter().filter_map(|clause| self.add_clause(&mut entry, clause)).collect();
        if let ([clause], true) = (&clauses[..], words.take("FIRST") || words.is_at(words.at, "AFTER")) {
            let after = if words.take("AFTER") { words.name() } else { None };
            move_column(&mut entry, clause, self.engine, after.as_deref());
        }
        self.entries.insert(index, entry);
        for (sequence, sql, owner) in sequences {
            self.add(sequence.clone(), Kind::Sequence, sql);
            self.own(&sequence, Some(owner));
        }
    }

    fn rename(&mut self, old: &Path, new: Path) {
        let engine = self.engine;
        let Some(entry) = self.touch(old) else { return };
        entry.schema.clone_from(&new.0);
        entry.object.name.clone_from(&new.1);
        if let Some(table) = &mut entry.table {
            table.name.clone_from(&new.1);
        }
        for entry in &mut self.entries {
            let is_it = entry.schema == new.0 && entry.object.name == new.1;
            let keys = |part: &&mut Part| part.kind == PartKind::ForeignKey || is_it && part.place == Place::Apart;
            for part in entry.object.parts.iter_mut().filter(keys) {
                part.sql = with_name(engine, &part.sql, &old.1, &new.1);
            }
        }
        self.schemas.insert(new.0);
    }

    /// The foreign keys of other tables follow as well.
    fn rename_column(&mut self, path: &Path, old: &str, new: &str) {
        let Some(index) = self.position(path, |kind| kind == Kind::Table || kind.is_view()) else { return };
        let engine = self.engine;
        for (at, entry) in self.entries.iter_mut().enumerate() {
            for part in entry.object.parts.iter_mut().filter(|part| part.kind == PartKind::ForeignKey) {
                let Some(key) = KeyColumns::of(engine, &part.sql, &entry.schema) else { continue };
                let refers = same_name(engine, &key.target.0, &path.0) && same_name(engine, &key.target.1, &path.1);
                let KeyColumns { own, targets, .. } = key;
                // From the end, so that the places in front of it stay the same.
                for group in [targets.filter(|_| refers), (at == index).then_some(own)].into_iter().flatten() {
                    let renamed = with_name(engine, &part.sql[group.clone()], old, new);
                    part.sql.replace_range(group, &renamed);
                }
            }
        }
        rename_column(engine, &mut self.entries[index], old, new);
    }

    fn rename_other(&mut self, old: &Path, kind: Kind, new: Option<String>) {
        let Some((new, index)) = new.zip(self.position(old, |found| found == kind)) else { return };
        let engine = self.engine;
        let entry = &mut self.entries[index];
        entry.spots.push(self.spot.clone());
        entry.object.sql = with_name(engine, &entry.object.sql, &old.1, &new);
        entry.object.name = new;
    }

    fn add_value(&mut self, path: &Path, words: &mut Words) {
        let value = words.word(words.at).to_owned();
        words.at += 1;
        let place = if words.take("BEFORE") { Some(false) } else { words.take("AFTER").then_some(true) };
        let next_to = words.word(words.at).to_owned();
        let Some(index) = self.position(path, |kind| kind == Kind::Type) else { return };
        let engine = self.engine;
        let entry = &mut self.entries[index];
        entry.spots.push(self.spot.clone());
        let Some((values, _)) = take_apart(&entry.object.sql, engine.dialect()) else { return };
        let mut values: Vec<String> = values.into_iter().map(str::to_owned).collect();
        let at = place.and_then(|after| Some(values.iter().position(|old| *old == next_to)? + usize::from(after)));
        values.insert(at.unwrap_or(values.len()), value);
        let head = entry.object.sql.split('(').next().unwrap_or_default().trim_end().to_owned();
        entry.object.sql = format!("{head} ({})", values.join(", "));
    }

    // ------------------------------------------------------------------------
    // DROP and comments
    // ------------------------------------------------------------------------

    fn drop(&mut self, mut words: Words) {
        let kinds = [
            ("TABLE", Kind::Table),
            ("FOREIGN TABLE", Kind::Table),
            ("VIEW", Kind::View),
            ("MATERIALIZED VIEW", Kind::MaterializedView),
            ("SEQUENCE", Kind::Sequence),
            ("TYPE", Kind::Type),
            ("DOMAIN", Kind::Type),
            ("FUNCTION", Kind::Function),
            ("PROCEDURE", Kind::Procedure),
            ("PROC", Kind::Procedure),
        ];
        for (start, kind) in kinds {
            if !words.take(start) {
                continue;
            }
            words.skip(&["IF EXISTS"]);
            while let Some(path) = self.path(&mut words) {
                let arguments = words.take_group().map(|group| argument_types(self.engine, group));
                let is_it = |entry: &Entry| {
                    let is_same = arguments.as_ref().is_none_or(|arguments| *arguments == entry.object.arguments);
                    entry.object.kind == kind
                        && entry.schema == path.0
                        && self.same_name(&entry.object.name, &path.1)
                        && is_same
                };
                let gone: Vec<bool> = self.entries.iter().map(is_it).collect();
                let mut gone = gone.into_iter();
                self.entries.retain(|_| !gone.next().unwrap_or(false));
                if kind == Kind::Table {
                    // The numbers of a table go with it.
                    let owner = format!("OWNED BY {}.", identifier(self.engine, &path.1));
                    let owns = |entry: &Entry| {
                        entry.schema == path.0
                            && entry.object.parts(PartKind::Owner).any(|part| part.sql.contains(&owner))
                    };
                    self.entries.retain(|entry| !owns(entry));
                }
                if !words.take(",") {
                    break;
                }
            }
            return;
        }
        if words.take("SCHEMA") || words.take("DATABASE") {
            words.skip(&["IF EXISTS"]);
            if let Some(schema) = words.name() {
                self.entries.retain(|entry| entry.schema != schema);
                self.schemas.retain(|name| *name != schema || *name == self.home);
            }
            return;
        }
        let kind = if words.take("INDEX") {
            PartKind::Index
        } else if words.take("TRIGGER") {
            PartKind::Trigger
        } else {
            return;
        };
        words.skip(&["CONCURRENTLY", "IF EXISTS"]);
        let Some((schema, name)) = self.path(&mut words) else { return };
        let on = if words.take("ON") { self.path(&mut words).map(|(_, table)| table) } else { None };
        for entry in self.entries.iter_mut().filter(|entry| entry.schema == schema) {
            if on.as_ref().is_none_or(|table| entry.object.name.eq_ignore_ascii_case(table)) {
                let count = entry.object.parts.len();
                entry.object.parts.retain(|part| part.kind != kind || !part.name.eq_ignore_ascii_case(&name));
                if entry.object.parts.len() < count {
                    entry.spots.push(self.spot.clone());
                }
            }
        }
    }

    fn comment(&mut self, mut words: Words) {
        let kinds = ["TABLE", "VIEW", "MATERIALIZED VIEW", "FOREIGN TABLE", "COLUMN"];
        let Some(what) = kinds.into_iter().find(|what| words.take(what)) else { return };
        let Some(mut names) = words.table().map(|table| table.0) else { return };
        let column = if what == "COLUMN" { names.pop() } else { None };
        let Some(name) = names.pop() else { return };
        let path = (names.pop().unwrap_or_else(|| self.current.clone()), name);
        words.take("IS");
        let text = words.rest();
        let on = [Some(self.name(&path)), column.as_ref().map(|name| identifier(self.engine, name))];
        let on = on.into_iter().flatten().collect::<Vec<_>>().join(".");
        let value = string_value(self.engine, text);
        let sql = value.is_some().then(|| format!("COMMENT ON {what} {on} IS {text}"));
        self.set_comment(&path, column, value, sql);
    }

    /// `EXEC sp_addextendedproperty N'MS_Description', N'…', N'SCHEMA', N'dbo', N'TABLE', N'orders', N'COLUMN', N'note'`,
    /// which is how SQL Server keeps a comment. The arguments can also have their names in front.
    fn describe(&mut self, mut words: Words) {
        words.take("sys .");
        if self.engine != Engine::SqlServer || !words.word(words.at).to_lowercase().ends_with("sp_addextendedproperty")
        {
            return;
        }
        let strings = words.tokens.iter().filter(|token| token.kind == TokenKind::String);
        let strings: Vec<String> =
            strings.filter_map(|token| string_value(self.engine, &words.sql[token.range()])).collect();
        let [kind, value, _, schema, level, table, rest @ ..] = &strings[..] else { return };
        if kind != "MS_Description" {
            return;
        }
        let column = rest.get(1).cloned();
        let kind = if level.eq_ignore_ascii_case("view") { "VIEW" } else { "TABLE" };
        let sql = crate::change::mssql_comment(schema, (kind, table), column.as_deref(), "", value);
        self.set_comment(&(schema.clone(), table.clone()), column, Some(value.clone()), sql);
    }

    fn set_comment(&mut self, path: &Path, column: Option<String>, value: Option<String>, sql: Option<String>) {
        let Some(entry) = self.touch(path) else { return };
        let name = column.clone().unwrap_or_default();
        entry.object.parts.retain(|part| part.kind != PartKind::Comment || part.name != name);
        entry.object.parts.extend(sql.map(|sql| Part::new(PartKind::Comment, name, sql, Place::Apart)));
        let Some(table) = &mut entry.table else { return };
        match column {
            None => table.comment = value,
            Some(column) => {
                let info = table.columns.iter_mut().find(|info| info.name.eq_ignore_ascii_case(&column));
                info.into_iter().for_each(|info| info.comment.clone_from(&value));
            }
        }
    }
}

fn same_name(engine: Engine, a: &str, b: &str) -> bool {
    if engine.is_postgres_like() { a == b } else { a.eq_ignore_ascii_case(b) }
}

// ----------------------------------------------------------------------------
// The parts of a table
// ----------------------------------------------------------------------------

fn set_column(entry: &mut Entry, mut info: ColumnInfo, sql: String) {
    let Some(table) = &mut entry.table else { return };
    let Some(old) = table.columns.iter_mut().find(|old| old.name.eq_ignore_ascii_case(&info.name)) else { return };
    info.primary_key = old.primary_key;
    info.not_null |= old.primary_key;
    info.comment = info.comment.or(old.comment.take());
    let part = entry.object.parts.iter_mut().find(|part| part.kind == PartKind::Column && part.name == old.name);
    if let Some(part) = part {
        (part.name, part.sql) = (info.name.clone(), sql);
    }
    *old = info;
}

fn move_column(entry: &mut Entry, clause: &str, engine: Engine, after: Option<&str>) {
    let Some(name) = Words::new(engine, clause).name() else { return };
    let Some(table) = &mut entry.table else { return };
    let place = |names: Vec<&str>| {
        let from = names.iter().position(|other| other.eq_ignore_ascii_case(&name))?;
        let to = match after {
            Some(after) => names.iter().position(|other| other.eq_ignore_ascii_case(after))? + 1,
            None => 0,
        };
        Some((from, if from < to { to - 1 } else { to }))
    };
    if let Some((from, to)) = place(table.columns.iter().map(|info| info.name.as_str()).collect()) {
        let info = table.columns.remove(from);
        table.columns.insert(to, info);
    }
    let parts = &mut entry.object.parts;
    let (mut columns, others): (Vec<Part>, Vec<Part>) = parts.drain(..).partition(|part| part.kind == PartKind::Column);
    if let Some((from, to)) = place(columns.iter().map(|part| part.name.as_str()).collect()) {
        let part = columns.remove(from);
        columns.insert(to, part);
    }
    parts.extend(columns.into_iter().chain(others));
}

fn rename_column(engine: Engine, entry: &mut Entry, old: &str, new: &str) {
    for part in entry.object.parts.iter_mut().filter(|part| part.kind != PartKind::ForeignKey) {
        part.sql = with_name(engine, &part.sql, old, new);
        if matches!(part.kind, PartKind::Column | PartKind::Comment) && part.name == old {
            part.name = new.to_owned();
        }
    }
    let columns = entry.table.iter_mut().flat_map(|table| &mut table.columns);
    columns.filter(|info| info.name == old).for_each(|info| info.name = new.to_owned());
}

fn drop_from_table(engine: Engine, entry: &mut Entry, words: &mut Words) {
    let is = |a: &str, b: &str| if engine.is_postgres_like() { a == b } else { a.eq_ignore_ascii_case(b) };
    if words.take("PRIMARY KEY") {
        let is_it = |part: &Part| part.name == "PRIMARY" || Words::new(engine, &part.sql).has("PRIMARY KEY");
        entry.object.parts.retain(|part| part.kind != PartKind::Key || !is_it(part));
        let columns = entry.table.iter_mut().flat_map(|table| &mut table.columns);
        columns.for_each(|info| info.primary_key = false);
        return;
    }
    let is_other = ["CONSTRAINT", "FOREIGN KEY", "INDEX", "KEY", "CHECK"].iter().any(|what| words.take(what));
    if !is_other {
        words.take("COLUMN");
    }
    words.skip(&["IF EXISTS"]);
    let Some(name) = words.name() else { return };
    if is_other {
        let is_primary = |part: &Part| {
            part.kind == PartKind::Key && is(&part.name, &name) && part.sql.to_uppercase().contains("PRIMARY KEY")
        };
        if entry.object.parts.iter().any(is_primary) {
            let columns = entry.table.iter_mut().flat_map(|table| &mut table.columns);
            columns.for_each(|info| info.primary_key = false);
        }
        entry.object.parts.retain(|part| part.kind == PartKind::Column || !is(&part.name, &name));
        return;
    }
    entry.table.iter_mut().for_each(|table| table.columns.retain(|info| !is(&info.name, &name)));
    // PostgreSQL also drops the keys and indexes that need the column.
    let (schema, table) = (entry.schema.clone(), entry.object.name.clone());
    let uses = |part: &Part| {
        if part.kind == PartKind::ForeignKey {
            let Some((own, target, targets, _)) = foreign_key(engine, &part.sql, &schema) else { return false };
            let is_own = is(&target.0, &schema) && is(&target.1, &table);
            return own.iter().chain(targets.iter().filter(|_| is_own)).any(|column| is(column, &name));
        }
        let words = Words::new(engine, &part.sql);
        let is_it = |at: usize| words.tokens[at].kind != TokenKind::String && is(&unquote(words.word(at)), &name);
        !matches!(part.kind, PartKind::Column | PartKind::Options) && (0..words.tokens.len()).any(is_it)
    };
    entry.object.parts.retain(|part| if part.kind == PartKind::Column { !is(&part.name, &name) } else { !uses(part) });
}

/// `MODIFY name NOT NULL` of Oracle leaves the rest of the column as it is. Returns the rules that stand in it as well.
fn modify_column(entry: &mut Entry, clause: &Words) -> Vec<String> {
    let engine = Engine::Oracle;
    let Some(Column { info: new, constraints, says_null, .. }) = column(engine, clause.rest()) else {
        return Vec::new();
    };
    let columns = entry.table.iter_mut().flat_map(|table| &mut table.columns);
    let Some(info) = columns.into_iter().find(|info| info.name == new.name) else { return Vec::new() };
    if !new.type_name.is_empty() {
        info.type_name = new.type_name;
    }
    if clause.has("DEFAULT") && !new.identity {
        info.default = new.default;
    }
    info.identity |= new.identity;
    info.not_null = (info.not_null || new.not_null) && !says_null;
    let sql = design::definition(engine, &ColumnInfo { primary_key: false, ..info.clone() });
    let part = entry.object.parts.iter_mut().find(|part| part.kind == PartKind::Column && part.name == info.name);
    part.into_iter().for_each(|part| part.sql.clone_from(&sql));
    let rule = |Constraint { name, sql }: Constraint| match name {
        Some(name) => format!("CONSTRAINT {} {sql}", identifier(engine, &name)),
        None => sql,
    };
    constraints.into_iter().map(rule).collect()
}

fn alter_column(engine: Engine, entry: &mut Entry, name: &str, words: &mut Words) {
    let columns = entry.table.iter_mut().flat_map(|table| &mut table.columns);
    let Some(info) = columns.into_iter().find(|info| info.name.eq_ignore_ascii_case(name)) else { return };
    if words.take("SET DEFAULT") {
        info.default = Some(words.rest().to_owned());
    } else if words.take("DROP DEFAULT") {
        info.default = None;
    } else if words.take("SET NOT NULL") {
        info.not_null = true;
    } else if words.take("DROP NOT NULL") {
        info.not_null = false;
    } else if words.take("SET DATA TYPE") || words.take("TYPE") {
        info.type_name = type_name(engine, words.take_until(&["COLLATE", "USING"]));
        info.attributes = words.take("COLLATE").then(|| format!("COLLATE {}", words.take_until(&["USING"])));
    } else if words.take("ADD GENERATED") {
        info.identity = true;
        info.not_null = true;
    } else if words.take("DROP IDENTITY") {
        info.identity = false;
    } else if engine == Engine::SqlServer && !words.is_done() && !words.is_at(words.at, "ADD") {
        let clause = format!("{} {}", identifier(engine, name), words.rest());
        let Some(Column { info: new, .. }) = column(engine, &clause) else { return };
        (info.type_name, info.not_null, info.attributes) = (new.type_name, new.not_null, new.attributes);
    } else {
        return;
    }
    let sql = design::definition(engine, &ColumnInfo { primary_key: false, ..info.clone() });
    let part = entry.object.parts.iter_mut().find(|part| part.kind == PartKind::Column && part.name == info.name);
    part.into_iter().for_each(|part| part.sql.clone_from(&sql));
}

/// The SQL with another word wherever this name stands.
fn with_name(engine: Engine, sql: &str, old: &str, new: &str) -> String {
    let words = Words::new(engine, sql);
    let mut sql = sql.to_owned();
    for (at, token) in words.tokens.iter().enumerate().rev() {
        let is_name = matches!(token.kind, TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Keyword);
        let text = words.word(at);
        let is_it =
            if token.kind == TokenKind::QuotedIdent { unquote(text) == old } else { text.eq_ignore_ascii_case(old) };
        if is_name && is_it {
            sql.replace_range(token.range(), &identifier(engine, new));
        }
    }
    sql
}

/// Where the lists of columns stand in the SQL of a foreign key.
struct KeyColumns {
    own: Range<usize>,
    target: Path,
    targets: Option<Range<usize>>,
}

impl KeyColumns {
    fn of(engine: Engine, sql: &str, schema: &str) -> Option<Self> {
        let group = |words: &mut Words| {
            let start = words.tokens.get(words.at)?.start;
            Some(start..start + words.take_group()?.len())
        };
        let mut words = Words::new(engine, sql);
        words.take_until(&["("]);
        let own = group(&mut words)?;
        words.take("REFERENCES").then_some(())?;
        let (target_schema, table) = words.path()?;
        let target = (target_schema.unwrap_or_else(|| schema.to_owned()), table);
        Some(Self { own, target, targets: group(&mut words) })
    }
}

/// The columns, the table, its columns and the rest of a foreign key.
pub(super) fn foreign_key(engine: Engine, sql: &str, schema: &str) -> Option<(Vec<String>, Path, Vec<String>, String)> {
    let mut words = Words::new(engine, sql);
    if words.take("CONSTRAINT") {
        words.name()?;
    }
    words.take("FOREIGN KEY").then_some(())?;
    if words.word(words.at) != "(" {
        words.name();
    }
    let names = |group: &str| {
        let words = Words::new(engine, group);
        let is_name = |token: &&ripgrip_sql::Token| !matches!(token.kind, TokenKind::Punct | TokenKind::Operator);
        words
            .tokens
            .iter()
            .filter(is_name)
            .map(|token| ripgrip_sql::name_of(&group[token.range()], engine.dialect()))
            .collect::<Vec<_>>()
    };
    let columns = names(words.take_group()?);
    words.take("REFERENCES").then_some(())?;
    let (target_schema, table) = words.path()?;
    let targets = words.take_group().map(names).unwrap_or_default();
    Some((columns, (target_schema.unwrap_or_else(|| schema.to_owned()), table), targets, words.rest().to_owned()))
}

/// The name that PostgreSQL would give. That of SQL Server has a number in it that nobody can know.
fn made_up_name(object: &Object, kind: PartKind, sql: &str, columns: &[String]) -> String {
    let sql = sql.to_uppercase();
    let end = match kind {
        PartKind::ForeignKey => "fkey",
        PartKind::Check => "check",
        _ if sql.starts_with("PRIMARY") => "pkey",
        _ if sql.starts_with("EXCLUDE") => "excl",
        _ => "key",
    };
    let mut parts = vec![object.name.as_str()];
    if end != "pkey" && (end != "check" || columns.len() == 1) {
        parts.extend(columns.iter().map(String::as_str));
    }
    parts.push(end);
    let name = parts.join("_");
    let is_taken = |name: &str| object.parts.iter().any(|part| part.name == name);
    if !is_taken(&name) {
        return name;
    }
    (1..).map(|number| format!("{name}{number}")).find(|name| !is_taken(name)).unwrap_or(name)
}

/// The types that tell routines with one name apart, as PostgreSQL lists them.
pub(super) fn argument_types(engine: Engine, group: &str) -> String {
    if !engine.is_postgres_like() || group.len() < 2 {
        return String::new();
    }
    let words = Words::new(engine, &group[1..group.len() - 1]);
    let mut types = Vec::new();
    for mut argument in words.parts() {
        if argument.is_done() || argument.take("OUT") {
            continue;
        }
        argument.skip(&["IN", "INOUT", "VARIADIC"]);
        let start = argument.at;
        let sql = argument.take_until(&["DEFAULT", "="]);
        let written = argument.text(start..argument.at);
        // `a integer`, but also only `integer`.
        let name = crate::template::parameter_name(sql);
        let sql = match name {
            Some(name) if written.len() > name.len() => written[name.len()..].trim_start(),
            _ => written,
        };
        types.push(without_length(&type_name(engine, sql)));
    }
    types.join(", ")
}

/// Arguments have no length.
fn without_length(type_name: &str) -> String {
    match (type_name.find('('), type_name.find(')')) {
        (Some(open), Some(close)) if open < close => format!("{}{}", &type_name[..open], &type_name[close + 1..]),
        _ => type_name.to_owned(),
    }
}

fn table_comment(object: &Object) -> Option<String> {
    let options = object.parts(PartKind::Options).next()?;
    let mut words = Words::new(Engine::Mysql, &options.sql);
    words.take_until(&["COMMENT"]);
    words.take("COMMENT").then_some(())?;
    words.take("=");
    string_value(Engine::Mysql, words.word(words.at))
}

/// Blanks out what is for `psql` and no SQL: its own commands, and the rows behind `COPY … FROM stdin`. All else stays
/// in its place.
fn without_client_lines(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut in_rows = false;
    for line in text.split_inclusive('\n') {
        let is_end = in_rows && line.trim_end() == "\\.";
        if in_rows || line.starts_with('\\') {
            plain.extend(
                line.chars().flat_map(|c| std::iter::repeat_n(if c == '\n' { '\n' } else { ' ' }, c.len_utf8())),
            );
        } else {
            plain += line;
            let line = line.to_uppercase();
            in_rows = line.starts_with("COPY ") && line.trim_end().ends_with("FROM STDIN;");
        }
        in_rows &= !is_end;
    }
    plain
}
