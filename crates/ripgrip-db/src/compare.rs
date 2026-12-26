//! What differs between two schemas, and the SQL that makes one like the other.

use std::collections::HashSet;

use ripgrip_sql::{Dialect, TokenKind, tokenize};

use crate::{
    ColumnInfo, Engine, Schema, Table, Value,
    complete::identifier,
    design::postgres_changes,
    edit::literal,
    rebuild,
    structure::{Kind, Object, Part, PartKind, Place, Structure, enter, needs, same_sql},
};

/// Two schemas next to each other.
pub struct Comparison {
    /// How the other one should be.
    model: Structure,
    target: Structure,
    pub differences: Vec<Difference>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Create,
    Drop,
    Alter,
}

/// An object that is not the same in both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    pub kind: Kind,
    pub name: String,
    /// The types of those of a routine.
    pub arguments: String,
    pub change: Change,
    /// The parts of an object that changes.
    pub details: Vec<Detail>,
    /// What stays different, as there is no SQL for it.
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    pub change: Change,
    /// `None` for the definition of the object itself.
    pub part: Option<PartKind>,
    /// Such as "column note text".
    pub text: String,
}

impl Difference {
    /// Rows or values are lost with this change.
    pub fn loses_data(&self) -> bool {
        let column = |detail: &Detail| (detail.change, detail.part) == (Change::Drop, Some(PartKind::Column));
        self.kind == Kind::Table && (self.change == Change::Drop || self.details.iter().any(column))
    }
}

fn same_object(a: &Object, b: &Object) -> bool {
    let is_view = a.kind.is_view() && b.kind.is_view();
    (a.kind == b.kind || is_view) && (&a.name, &a.arguments) == (&b.name, &b.arguments)
}

impl Comparison {
    /// Both have to come from the same kind of database.
    pub fn new(model: Structure, target: Structure) -> Self {
        let mut differences = Vec::new();
        let difference = |object: &Object, change| Difference {
            kind: object.kind,
            name: object.name.clone(),
            arguments: object.arguments.clone(),
            change,
            details: Vec::new(),
            problems: Vec::new(),
        };
        for wanted in &model.objects {
            match target.objects.iter().find(|object| same_object(object, wanted)) {
                None => differences.push(difference(wanted, Change::Create)),
                Some(now) => {
                    let mut steps = Steps::default();
                    let pair = Pair { engine: model.engine, wanted, now, schemas: (&model.schema, &target.schema) };
                    pair.compare(&mut steps);
                    if !steps.details.is_empty() {
                        let (details, problems) = (steps.details, steps.problems);
                        differences.push(Difference { details, problems, ..difference(wanted, Change::Alter) });
                    }
                }
            }
        }
        let is_gone = |object: &&Object| !model.objects.iter().any(|wanted| same_object(wanted, object));
        differences.extend(target.objects.iter().filter(is_gone).map(|object| difference(object, Change::Drop)));
        differences.sort_by(|a, b| (a.kind, &a.name, &a.arguments).cmp(&(b.kind, &b.name, &b.arguments)));
        Self { model, target, differences }
    }

    /// What is in one of the schemas and cannot be compared.
    pub fn left_out(&self) -> Vec<String> {
        let mut left_out: Vec<String> = self.model.left_out.iter().chain(&self.target.left_out).cloned().collect();
        left_out.sort();
        left_out.dedup();
        left_out
    }

    /// The statements that make the chosen differences go away. They name the schema only
    /// once, at the start.
    pub fn migration(&self, is_chosen: impl Fn(usize) -> bool) -> Vec<String> {
        let engine = self.model.engine;
        let chosen: Vec<&Difference> = self
            .differences
            .iter()
            .enumerate()
            .filter(|(index, _)| is_chosen(*index))
            .map(|(_, found)| found)
            .collect();
        let change_of = |object: &Object| {
            let is_same = |found: &&&Difference| {
                let same_kind = found.kind == object.kind || found.kind.is_view() && object.kind.is_view();
                same_kind && (&found.name, &found.arguments) == (&object.name, &object.arguments)
            };
            chosen.iter().find(is_same).map(|found| found.change)
        };

        let alter = |object: &Object, steps: &mut Steps| {
            if let Some(now) = self.target.objects.iter().find(|now| same_object(now, object)) {
                let schemas = (&self.model.schema, &self.target.schema);
                Pair { engine, wanted: object, now, schemas }.compare(steps);
            }
        };
        let altered = || self.model.objects.iter().filter(|object| change_of(object) == Some(Change::Alter));
        let mut trial = Steps::default();
        altered().for_each(|object| alter(object, &mut trial));
        let again = self.made_again(&trial.retyped);

        let mut steps = Steps::default();
        for object in &self.model.objects {
            match change_of(object) {
                Some(Change::Create) => steps.create(engine, object),
                Some(Change::Alter) => alter(object, &mut steps),
                // As it was, but in the place where the new views can use it.
                _ => again.iter().filter(|old| same_object(old, object)).for_each(|old| steps.create(engine, old)),
            }
        }
        let is_known = |object: &&&Object| self.model.objects.iter().any(|wanted| same_object(wanted, object));
        for object in again.iter().filter(|object| !is_known(object) && change_of(object).is_none()) {
            steps.create(engine, object);
        }

        let gone: Vec<&Object> =
            self.target.objects.iter().filter(|object| change_of(object) == Some(Change::Drop)).collect();
        let is_dropped = |object: &&Object| {
            object.kind.is_view()
                && (trial.retyped.contains(&object.name) || again.contains(object) || gone.contains(object))
        };
        // A view can only go after those that read it.
        let views = self.target.objects.iter().rev().filter(is_dropped).map(|object| drop(engine, object));
        steps.unlink = views.chain(steps.unlink).collect();
        self.drop_tables(&gone, &mut steps);
        for object in gone.iter().rev().filter(|object| object.kind != Kind::Table && !object.kind.is_view()) {
            steps.clean.push(drop(engine, object));
        }
        steps.into_statements(engine, &self.target.schema.name)
    }

    /// The same as a script. Afterwards, the session looks into the usual schemas again.
    pub fn script(&self, is_chosen: impl Fn(usize) -> bool) -> String {
        let mut statements = self.migration(is_chosen);
        if self.model.engine == Engine::Postgres {
            let set = |sql: &String| Some(format!("RESET {}", sql.strip_prefix("SET ")?.split(' ').next()?));
            let reset: Vec<String> = statements.iter().filter_map(set).collect();
            statements.extend(reset);
        }
        statements.iter().map(|sql| format!("{sql};")).collect::<Vec<_>>().join("\n\n")
    }

    /// The views that PostgreSQL would not let a change pass: those that read a column
    /// which gets another type, and those that read a view which is made again.
    fn made_again(&self, retyped: &HashSet<String>) -> Vec<&Object> {
        if self.target.engine != Engine::Postgres || retyped.is_empty() {
            return Vec::new();
        }
        let objects = &self.target.objects;
        let needs = needs(objects, Dialect::Postgres);
        let mut touched: HashSet<usize> =
            (0..objects.len()).filter(|index| retyped.contains(&objects[*index].name)).collect();
        let mut found = Vec::new();
        // An object comes after those that it needs, so one pass finds them all.
        for (index, object) in objects.iter().enumerate() {
            let reads = object.kind.is_view() && needs[index].iter().any(|need| touched.contains(need));
            if reads && touched.insert(index) {
                found.push(object);
            }
        }
        found
    }

    /// A table can only go after those that refer to it.
    fn drop_tables(&self, gone: &[&Object], steps: &mut Steps) {
        let engine = self.target.engine;
        let mut left: Vec<&Object> = gone.iter().copied().filter(|object| object.kind == Kind::Table).collect();
        let refers = |from: &Object, to: &Object| {
            let table = self.target.schema.tables.iter().find(|table| table.name == from.name);
            from.name != to.name
                && table.is_some_and(|table| table.foreign_keys.iter().any(|key| key.target_table == to.name))
        };
        while !left.is_empty() {
            let free = left.iter().position(|table| !left.iter().any(|other| refers(other, table)));
            let table = left.remove(free.unwrap_or(0));
            if free.is_none() && engine != Engine::Sqlite {
                for other in left.iter().filter(|other| refers(other, table)) {
                    let keys = self.target.schema.tables.iter().filter(|known| known.name == other.name);
                    let keys = keys.flat_map(|known| &known.foreign_keys).filter(|key| key.target_table == table.name);
                    for key in keys {
                        steps.unlink.push(drop_foreign_key(engine, &other.name, &key.name));
                    }
                }
            }
            steps.remove.push(drop(engine, table));
        }
    }
}

// ----------------------------------------------------------------------------
// The order of the statements
// ----------------------------------------------------------------------------

#[derive(Default)]
struct Steps {
    /// What holds others in place: foreign keys, triggers and indexes, and before them views.
    unlink: Vec<String>,
    remove: Vec<String>,
    /// Objects that are made or changed, each after those that it needs.
    build: Vec<String>,
    /// What nothing uses any more.
    clean: Vec<String>,
    link: Vec<String>,
    foreign_keys: Vec<String>,
    finish: Vec<String>,

    /// Tables with a column that gets another type, and views that are made again.
    retyped: HashSet<String>,
    makes_routine: bool,
    /// By a new one of SQLite, which must not look after foreign keys meanwhile.
    replaces_table: bool,
    details: Vec<Detail>,
    problems: Vec<String>,
}

impl Steps {
    fn create(&mut self, engine: Engine, object: &Object) {
        self.build.push(object.sql.clone());
        self.makes_routine |= object.kind.is_routine();
        for part in &object.parts {
            self.add(engine, object, part);
        }
    }

    /// Adds what did not come along with its object.
    fn add(&mut self, engine: Engine, object: &Object, part: &Part) {
        let Some(sql) = part.statement(&identifier(engine, &object.name)) else { return };
        match part.kind {
            PartKind::ForeignKey => self.foreign_keys.push(sql),
            PartKind::Trigger | PartKind::Comment => self.finish.push(sql),
            PartKind::Counter => {}
            _ => self.link.push(sql),
        }
    }

    fn into_statements(self, engine: Engine, schema: &str) -> Vec<String> {
        let Steps { unlink, remove, build, clean, link, foreign_keys, finish, makes_routine, replaces_table, .. } =
            self;
        let mut statements: Vec<String> = Vec::new();
        for mut step in [unlink, remove, build, clean, link, foreign_keys, finish] {
            statements.append(&mut step);
        }
        if statements.is_empty() {
            return statements;
        }
        // A routine may name a table that comes later.
        let checks =
            (makes_routine && engine == Engine::Postgres).then(|| "SET check_function_bodies = off".to_owned());
        let [off, on] = [rebuild::KEYS_OFF, rebuild::KEYS_ON].map(|sql| replaces_table.then(|| sql.to_owned()));
        enter(engine, schema).into_iter().chain(checks).chain(off).chain(statements).chain(on).collect()
    }
}

fn drop(engine: Engine, object: &Object) -> String {
    let name = identifier(engine, &object.name);
    match object.kind {
        // PostgreSQL drops a sequence together with the table that owns it.
        Kind::Sequence => format!("DROP SEQUENCE IF EXISTS {name}"),
        Kind::Function | Kind::Procedure if engine == Engine::Postgres => {
            format!("DROP {} {name}({})", object.kind.label().to_uppercase(), object.arguments)
        }
        Kind::Type if object.sql.starts_with("CREATE DOMAIN") => format!("DROP DOMAIN {name}"),
        kind => format!("DROP {} {name}", kind.label().to_uppercase()),
    }
}

fn drop_foreign_key(engine: Engine, table: &str, key: &str) -> String {
    let what = if engine == Engine::Mysql { "FOREIGN KEY" } else { "CONSTRAINT" };
    format!("ALTER TABLE {} DROP {what} {}", identifier(engine, table), identifier(engine, key))
}

// ----------------------------------------------------------------------------
// One object in two versions
// ----------------------------------------------------------------------------

struct Pair<'a> {
    engine: Engine,
    wanted: &'a Object,
    now: &'a Object,
    /// Of the wanted version, and of the one that is there.
    schemas: (&'a Schema, &'a Schema),
}

impl Pair<'_> {
    fn same(&self, a: &str, b: &str) -> bool {
        same_sql(a, b, self.engine.dialect())
    }

    /// Finds what differs, and how to change it.
    fn compare(&self, steps: &mut Steps) {
        let Pair { engine, wanted, now, .. } = *self;
        let name = identifier(engine, &wanted.name);
        let body_changed = !self.same(&wanted.sql, &now.sql);
        match wanted.kind {
            Kind::Table => return self.compare_table(steps),
            _ if !body_changed => {}
            Kind::View | Kind::MaterializedView => {
                steps.detail(Change::Alter, None, "definition");
                // The old one is dropped first, with all that belongs to it.
                steps.create(engine, wanted);
                steps.retyped.insert(wanted.name.clone());
                return;
            }
            Kind::Function | Kind::Procedure => {
                steps.detail(Change::Alter, None, "definition");
                // PostgreSQL can replace the body, but not the names of the arguments and what
                // comes back.
                let head = |sql: &str| sql.lines().take(2).map(str::to_owned).collect::<Vec<_>>();
                if engine != Engine::Postgres || head(&wanted.sql) != head(&now.sql) {
                    steps.build.push(drop(engine, now));
                }
                steps.create(engine, wanted);
                return;
            }
            Kind::Sequence => {
                steps.detail(Change::Alter, None, "options");
                steps.build.push(wanted.sql.replacen("CREATE", "ALTER", 1));
            }
            Kind::Type => {
                let values = enum_values(&now.sql).zip(enum_values(&wanted.sql));
                match values.and_then(|(now, wanted)| add_values(&name, &now, &wanted)) {
                    Some((values, mut sql)) => {
                        values
                            .into_iter()
                            .for_each(|value| steps.detail(Change::Create, None, format!("value {value}")));
                        steps.build.append(&mut sql);
                    }
                    None => {
                        steps.detail(Change::Alter, None, "definition");
                        steps.problems.push(format!("PostgreSQL has no statement that changes {name} like this"));
                    }
                }
            }
        }
        self.compare_parts_apart(steps, false);
    }

    fn compare_table(&self, steps: &mut Steps) {
        let table = format!("ALTER TABLE {}", identifier(self.engine, &self.wanted.name));
        let mut clauses = Vec::new();
        self.compare_keys(steps, &mut clauses);
        self.compare_columns(steps, &mut clauses);
        let is_key = |part: &&Part| matches!(part.kind, PartKind::Key | PartKind::Check | PartKind::Index);
        let inside = |part: &&Part| is_key(part) && part.place != Place::Apart;
        for part in self.wanted.parts.iter().filter(inside) {
            if self.find(part, self.now).is_none_or(|now| !self.same(&part.sql, &now.sql))
                && self.engine != Engine::Sqlite
            {
                clauses.push(format!("ADD {}", part.sql));
            }
        }
        self.compare_options(steps, &mut clauses);
        let is_replaced = self.engine == Engine::Sqlite && self.needs_new_table();
        if is_replaced {
            clauses.clear();
            self.replace_table(steps);
        }
        match (self.engine, clauses.as_slice()) {
            (_, []) => {}
            (Engine::Sqlite, clauses) => steps.build.extend(clauses.iter().map(|clause| format!("{table} {clause}"))),
            (_, [clause]) => steps.build.push(format!("{table} {clause}")),
            // All at once, as a numbered column and its key need each other in MySQL.
            (_, clauses) => steps.build.push(format!("{table}\n    {}", clauses.join(",\n    "))),
        }
        self.compare_parts_apart(steps, is_replaced);
    }

    /// The columns of both versions, if the explorer knows them.
    fn tables(&self) -> Option<(&Table, &Table)> {
        let find = |schema: &'_ Schema| schema.tables.iter().position(|table| table.name == self.wanted.name);
        let (wanted, now) = self.schemas;
        Some((&wanted.tables[find(wanted)?], &now.tables[find(now)?]))
    }

    /// Whether SQLite has no statement for a change of the table. A virtual table has to stay as it is.
    fn needs_new_table(&self) -> bool {
        let Some((wanted, now)) = self.tables() else { return false };
        if rebuild::is_virtual(&self.wanted.sql) || rebuild::is_virtual(&self.now.sql) {
            return false;
        }
        let differs = |part: &Part, other: &Object| match self.find(part, other) {
            Some(other) => !self.same(&part.sql, &other.sql),
            None => part.kind != PartKind::Column,
        };
        let changes = |object: &Object, other: &Object| {
            object.parts.iter().filter(|part| part.place == Place::Inside).any(|part| differs(part, other))
        };
        let has = |table: &Table, name: &str| table.columns.iter().any(|column| column.name == name);
        let added = wanted.columns.iter().filter(|column| !has(now, &column.name));
        let keys = now.foreign_keys.iter().map(|key| &key.columns);
        let keys = keys.chain(now.indexes.iter().filter(|index| index.constraint).map(|index| &index.columns));
        changes(self.wanted, self.now)
            || changes(self.now, self.wanted)
            || added.into_iter().any(|column| !rebuild::can_be_added(column))
            || keys.flatten().any(|column| !has(wanted, column))
    }

    fn replace_table(&self, steps: &mut Steps) {
        let Some((wanted, now)) = self.tables() else { return };
        let is_computed = |name: &str| wanted.columns.iter().any(|column| column.name == name && column.generated);
        let is_kept = |name: &&str| wanted.columns.iter().any(|column| column.name == *name) && !is_computed(name);
        let copied: Vec<&str> = now.columns.iter().map(|column| column.name.as_str()).filter(is_kept).collect();
        let schema = &self.schemas.1.name;
        steps.build.extend(rebuild::replace_table(schema, &now.name, &self.wanted.sql, &now.columns, &copied));
        steps.replaces_table = true;
    }

    fn find<'a>(&self, part: &Part, object: &'a Object) -> Option<&'a Part> {
        object.parts.iter().find(|other| (other.kind, &other.name) == (part.kind, &part.name))
    }

    /// Keys, checks and indexes that are a part of the table. This takes away the old ones.
    fn compare_keys(&self, steps: &mut Steps, clauses: &mut Vec<String>) {
        let is_key = |part: &&Part| {
            let kind = matches!(part.kind, PartKind::Key | PartKind::Check | PartKind::Index);
            // SQLite has no statement for a foreign key either.
            (kind || part.kind == PartKind::ForeignKey && self.engine == Engine::Sqlite) && part.place != Place::Apart
        };
        for part in self.now.parts.iter().filter(is_key) {
            let wanted = self.find(part, self.wanted);
            if wanted.is_some_and(|wanted| self.same(&wanted.sql, &part.sql)) {
                continue;
            }
            match wanted {
                Some(wanted) => steps.detail(Change::Alter, Some(part.kind), describe_change(part, wanted)),
                None => steps.detail(Change::Drop, Some(part.kind), describe(part)),
            }
            let name = identifier(self.engine, &part.name);
            clauses.extend(match (self.engine, part.kind) {
                (Engine::Sqlite, _) => None,
                (Engine::Mysql, PartKind::Key) => Some("DROP PRIMARY KEY".into()),
                (Engine::Mysql, PartKind::Index) => Some(format!("DROP INDEX {name}")),
                _ => Some(format!("DROP CONSTRAINT {name}")),
            });
        }
        for part in self.wanted.parts.iter().filter(is_key) {
            if self.find(part, self.now).is_none() {
                steps.detail(Change::Create, Some(part.kind), describe(part));
            }
        }
    }

    fn compare_columns(&self, steps: &mut Steps, clauses: &mut Vec<String>) {
        let engine = self.engine;
        for part in self.now.parts(PartKind::Column) {
            if self.find(part, self.wanted).is_none() {
                steps.detail(Change::Drop, Some(part.kind), describe(part));
                steps.retyped.insert(self.now.name.clone());
                clauses.push(format!("DROP COLUMN {}", identifier(engine, &part.name)));
            }
        }
        let columns: Vec<&Part> = self.wanted.parts(PartKind::Column).collect();
        for (index, part) in columns.iter().enumerate() {
            let name = identifier(engine, &part.name);
            let Some(now) = self.find(part, self.now) else {
                steps.detail(Change::Create, Some(part.kind), describe(part));
                let place = match (index.checked_sub(1), engine) {
                    (_, Engine::Postgres | Engine::Sqlite) => String::new(),
                    (None, _) => " FIRST".into(),
                    (Some(_), _) if index == columns.len() - 1 => String::new(),
                    (Some(before), _) => format!(" AFTER {}", identifier(engine, &columns[before].name)),
                };
                clauses.push(format!("ADD COLUMN {}{place}", part.sql));
                continue;
            };
            if self.same(&part.sql, &now.sql) {
                continue;
            }
            steps.detail(Change::Alter, Some(part.kind), describe_change(now, part));
            match engine {
                // The app does not compare schemas of SQL Server: it gives constraints without a name
                // another one each time, so two equal tables look different. And SQLite gets a new table.
                Engine::SqlServer | Engine::Sqlite | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => {}
                Engine::Mysql => clauses.push(format!("MODIFY COLUMN {}", part.sql)),
                Engine::Postgres => {
                    let info = |schema: &Schema| {
                        let table = schema.tables.iter().find(|table| table.name == self.wanted.name)?;
                        table.columns.iter().find(|column| column.name == part.name).cloned()
                    };
                    if let Some((wanted, before)) = info(self.schemas.0).zip(info(self.schemas.1)) {
                        if before.type_name != wanted.type_name || before.generated || wanted.generated {
                            steps.retyped.insert(self.now.name.clone());
                        }
                        self.compare_numbers(steps, &before, &wanted);
                        clauses.extend(postgres_column_changes(&name, &before, &wanted, part, now));
                    }
                }
            }
        }
    }

    /// The numbers for new rows can come from the column itself or from a sequence.
    fn compare_numbers(&self, steps: &mut Steps, before: &ColumnInfo, wanted: &ColumnInfo) {
        let engine = self.engine;
        let (table, column) = (identifier(engine, &self.now.name), identifier(engine, &wanted.name));
        let from_sequence = |info: &ColumnInfo| info.default.as_ref().is_some_and(|sql| sql.starts_with("nextval("));
        if before.identity && !wanted.identity {
            // Its hidden sequence often has the name that the new one will get.
            steps.unlink.push(format!("ALTER TABLE {table} ALTER COLUMN {column} DROP IDENTITY"));
        }
        let is_new = (wanted.identity, from_sequence(wanted)) != (before.identity, from_sequence(before));
        if is_new && (wanted.identity || from_sequence(wanted)) {
            let text = |text: &str| literal(engine, &Value::Text(text.to_owned()));
            steps.finish.push(format!(
                "SELECT setval(pg_get_serial_sequence({}, {}), COALESCE(max({column}), 0) + 1, false) FROM {table}",
                text(&table),
                text(&wanted.name)
            ));
        }
    }

    fn compare_options(&self, steps: &mut Steps, clauses: &mut Vec<String>) {
        let options =
            |object: &Object| object.parts(PartKind::Options).map(|part| part.sql.clone()).collect::<String>();
        let (now, wanted) = (options(self.now), options(self.wanted));
        if self.same(&now, &wanted) {
            return;
        }
        steps.detail(Change::Alter, Some(PartKind::Options), format!("options {now} → {wanted}"));
        if self.engine == Engine::Sqlite && self.needs_new_table() {
            return;
        }
        if self.engine != Engine::Mysql {
            steps.problems.push(format!("The options of {} can only be set for a new table", self.wanted.name));
            return;
        }
        let has = |text: &str, word: &str| text.to_uppercase().contains(word);
        // Partitions have to come last.
        let no_comment = has(&now, "COMMENT=") && !has(&wanted, "COMMENT=");
        let mut clause = format!("{}{wanted}", if no_comment { "COMMENT='' " } else { "" });
        if has(&now, "PARTITION BY") && !has(&wanted, "PARTITION BY") {
            clause += " REMOVE PARTITIONING";
        }
        clauses.push(clause);
    }

    /// Indexes, triggers, comments and foreign keys, which all have statements of their own. A new object
    /// needs all of them.
    fn compare_parts_apart(&self, steps: &mut Steps, is_new: bool) {
        let engine = self.engine;
        let is_apart = |part: &&Part| part.place != Place::Inside && part.kind != PartKind::Counter;
        let is_apart =
            |part: &&Part| is_apart(part) && (part.place == Place::Apart || part.kind == PartKind::ForeignKey);
        let object = identifier(engine, &self.now.name);
        for part in self.now.parts.iter().filter(is_apart) {
            let wanted = self.find(part, self.wanted);
            if wanted.is_some_and(|wanted| self.same(&wanted.sql, &part.sql)) {
                continue;
            }
            match wanted {
                Some(wanted) => steps.detail(Change::Alter, Some(part.kind), describe_change(part, wanted)),
                None => steps.detail(Change::Drop, Some(part.kind), describe(part)),
            }
            let name = identifier(engine, &part.name);
            let sql = match part.kind {
                PartKind::ForeignKey => drop_foreign_key(engine, &self.now.name, &part.name),
                PartKind::Index => format!("DROP INDEX {name}"),
                PartKind::Trigger if engine == Engine::Postgres => format!("DROP TRIGGER {name} ON {object}"),
                PartKind::Trigger => format!("DROP TRIGGER {name}"),
                // The new one replaces it.
                _ if wanted.is_some() => continue,
                PartKind::Owner => format!("ALTER SEQUENCE {object} OWNED BY NONE"),
                // The column of a comment may be gone, and its comment with it.
                _ if !part.name.is_empty() && !self.has_column(&part.name) => continue,
                _ => {
                    let what = part.sql.split(" IS ").next().unwrap_or_default();
                    format!("{what} IS NULL")
                }
            };
            steps.unlink.push(sql);
        }
        for part in self.wanted.parts.iter().filter(is_apart) {
            let now = self.find(part, self.now);
            if now.is_none() {
                steps.detail(Change::Create, Some(part.kind), describe(part));
            }
            if is_new || now.is_none_or(|now| !self.same(&now.sql, &part.sql)) {
                steps.add(engine, self.wanted, part);
            }
        }
    }

    fn has_column(&self, name: &str) -> bool {
        self.wanted.parts(PartKind::Column).any(|column| column.name == name)
    }
}

impl Steps {
    fn detail(&mut self, change: Change, part: Option<PartKind>, text: impl Into<String>) {
        self.details.push(Detail { change, part, text: text.into() });
    }
}

/// As in "index orders_by_status: CREATE INDEX …", or "column note text".
fn describe(part: &Part) -> String {
    let (kind, sql) = (part.kind.label(), one_line(&part.sql));
    match part.kind {
        PartKind::Column => format!("{kind} {sql}"),
        PartKind::Comment if part.name.is_empty() => kind.to_owned(),
        PartKind::Comment => format!("{kind} on {}", part.name),
        PartKind::Owner => kind.to_owned(),
        // Without a name of its own, the text stands in for it.
        _ if part.name == part.sql => format!("{kind} {sql}"),
        _ => format!("{kind} {}", part.name),
    }
}

fn describe_change(now: &Part, wanted: &Part) -> String {
    match now.kind {
        PartKind::Column => format!("column {} → {}", one_line(&now.sql), one_line(&wanted.sql)),
        _ => describe(wanted),
    }
}

fn one_line(sql: &str) -> String {
    sql.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ----------------------------------------------------------------------------
// PostgreSQL
// ----------------------------------------------------------------------------

fn postgres_column_changes(
    name: &str,
    before: &ColumnInfo,
    wanted: &ColumnInfo,
    wanted_part: &Part,
    now_part: &Part,
) -> Vec<String> {
    // The database computes it, so nothing is lost with a new one.
    if before.generated || wanted.generated {
        return vec![format!("DROP COLUMN {name}"), format!("ADD COLUMN {}", wanted_part.sql)];
    }
    let always = |part: &Part| part.sql.contains("GENERATED ALWAYS AS IDENTITY");
    let how = if always(wanted_part) { "ALWAYS" } else { "BY DEFAULT" };
    let as_wanted = |sql: String| sql.replace("ADD GENERATED BY DEFAULT", &format!("ADD GENERATED {how}"));
    let changes = postgres_changes(before, wanted).into_iter().filter(|sql| !sql.ends_with("DROP IDENTITY"));
    let mut clauses: Vec<String> = changes.map(as_wanted).collect();
    if before.identity && wanted.identity && always(now_part) != always(wanted_part) {
        clauses.push(format!("ALTER COLUMN {name} SET GENERATED {how}"));
    }
    clauses
}

/// The values of an enum, as SQL. `None` for other types.
fn enum_values(sql: &str) -> Option<Vec<&str>> {
    let dialect = Dialect::Postgres;
    let tokens = tokenize(sql, dialect);
    let is_enum = tokens.iter().any(|token| sql[token.range()].eq_ignore_ascii_case("enum"));
    let strings = tokens.iter().filter(|token| token.kind == TokenKind::String).map(|token| &sql[token.range()]);
    is_enum.then(|| strings.collect())
}

/// Values can be added to an enum, but not removed or moved.
fn add_values<'a>(name: &str, now: &[&str], wanted: &[&'a str]) -> Option<(Vec<&'a str>, Vec<String>)> {
    let kept: Vec<&str> = wanted.iter().copied().filter(|value| now.contains(value)).collect();
    if kept != now {
        return None;
    }
    let (mut values, mut statements) = (Vec::new(), Vec::new());
    for (index, value) in wanted.iter().enumerate().filter(|(_, value)| !now.contains(value)) {
        let place = match index.checked_sub(1) {
            Some(before) => format!("AFTER {}", wanted[before]),
            None => now.first().map(|first| format!("BEFORE {first}")).unwrap_or_default(),
        };
        values.push(*value);
        statements.push(format!("ALTER TYPE {name} ADD VALUE {value} {place}").trim_end().to_owned());
    }
    Some((values, statements))
}
