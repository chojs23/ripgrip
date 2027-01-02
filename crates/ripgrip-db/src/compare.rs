//! What differs between two schemas, and the SQL that makes one like the other.

use std::collections::HashSet;

use ripgrip_sql::{Dialect, Token, TokenKind, tokenize, tsql};

use crate::{
    ColumnInfo, Engine, Schema, Table, Value,
    change::mssql_comment,
    complete::identifier,
    ddl::{as_script, ended},
    ddl_files::adopt,
    design::{alter_table, mssql_changes, postgres_changes},
    edit::literal,
    oracle, rebuild,
    structure::{Kind, Object, Part, PartKind, Place, Structure, enter, name_inside, names, needs, same_sql, words},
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
    fn is_of(&self, object: &Object) -> bool {
        let same_kind = self.kind == object.kind || self.kind.is_view() && object.kind.is_view();
        same_kind && (&self.name, &self.arguments) == (&object.name, &object.arguments)
    }

    /// Rows or values are lost with this change.
    pub fn loses_data(&self) -> bool {
        let column = |detail: &Detail| (detail.change, detail.part) == (Change::Drop, Some(PartKind::Column));
        self.kind == Kind::Table && (self.change == Change::Drop || self.details.iter().any(column))
    }
}

/// The schema that changes.
#[derive(Clone, Copy)]
struct Site<'a> {
    engine: Engine,
    schema: &'a str,
}

impl Site<'_> {
    fn name(&self, name: &str) -> String {
        name_inside(self.engine, self.schema, name)
    }

    fn drop(&self, object: &Object) -> String {
        let name = self.name(&object.name);
        match object.kind {
            // PostgreSQL drops a sequence together with the table that owns it.
            Kind::Sequence => format!("DROP SEQUENCE IF EXISTS {name}"),
            Kind::Function | Kind::Procedure if self.engine.is_postgres_like() => {
                format!("DROP {} {name}({})", object.kind.label().to_uppercase(), object.arguments)
            }
            Kind::Type if object.sql.starts_with("CREATE DOMAIN") => format!("DROP DOMAIN {name}"),
            kind => format!("DROP {} {name}", kind.label().to_uppercase()),
        }
    }

    fn drop_foreign_key(&self, table: &str, key: &str) -> String {
        let what = if self.engine == Engine::Mysql { "FOREIGN KEY" } else { "CONSTRAINT" };
        format!("ALTER TABLE {} DROP {what} {}", self.name(table), identifier(self.engine, key))
    }
}

/// A column of MySQL that is computed whenever somebody reads it.
fn is_virtual(column: &Part) -> bool {
    let tokens = words(&column.sql, Dialect::Mysql);
    let is_word = |word: &str| {
        let is_it = |token: &Token| column.sql[token.range()].eq_ignore_ascii_case(word);
        tokens.iter().any(|token| token.kind != TokenKind::String && is_it(token))
    };
    is_word("generated") && !is_word("stored")
}

fn same_object(a: &Object, b: &Object) -> bool {
    let is_view = a.kind.is_view() && b.kind.is_view();
    (a.kind == b.kind || is_view) && (&a.name, &a.arguments) == (&b.name, &b.arguments)
}

impl Comparison {
    /// Both have to come from the same kind of database.
    pub fn new(model: Structure, target: Structure) -> Self {
        let is_named = model.engine == Engine::SqlServer && model.schema.name != target.schema.name;
        let mut model = if is_named { model.moved_to(&target.schema.name) } else { model };
        let mut target = target;
        if model.is_written {
            adopt(&mut model, &target);
        } else if target.is_written {
            adopt(&mut target, &model);
        }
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
                    let site = Site { engine: target.engine, schema: &target.schema.name };
                    Pair { site, wanted, now, schemas: (&model.schema, &target.schema) }.compare(&mut steps);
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

    /// The object as it should be. `None` for one that should go away.
    pub fn wanted(&self, difference: &Difference) -> Option<&Object> {
        self.model.objects.iter().find(|object| difference.is_of(object))
    }

    /// Everything as it should be.
    pub(crate) fn model(&self) -> &[Object] {
        &self.model.objects
    }

    /// The schema that changes.
    pub fn target_schema(&self) -> &str {
        &self.target.schema.name
    }

    fn site(&self) -> Site<'_> {
        Site { engine: self.target.engine, schema: &self.target.schema.name }
    }

    /// The statements that make the chosen differences go away. They name the schema only
    /// once, at the start, if there is a way to go into it.
    pub fn migration(&self, is_chosen: impl Fn(usize) -> bool) -> Vec<String> {
        let site = self.site();
        let chosen: Vec<&Difference> = self
            .differences
            .iter()
            .enumerate()
            .filter(|(index, _)| is_chosen(*index))
            .map(|(_, found)| found)
            .collect();
        let change_of = |object: &Object| chosen.iter().find(|found| found.is_of(object)).map(|found| found.change);

        let alter = |object: &Object, steps: &mut Steps| {
            if let Some(now) = self.target.objects.iter().find(|now| same_object(now, object)) {
                let schemas = (&self.model.schema, &self.target.schema);
                Pair { site, wanted: object, now, schemas }.compare(steps);
            }
        };
        let altered = || self.model.objects.iter().filter(|object| change_of(object) == Some(Change::Alter));
        let mut trial = Steps::default();
        altered().for_each(|object| alter(object, &mut trial));
        let readers = self.readers(&trial.retyped);
        // SQL Server only insists on views that promise to stay as they are. The others remember the
        // columns that they had, and have to look again.
        let is_free = |view: &&Object| {
            site.engine == Engine::SqlServer && !names(&view.sql, Dialect::TSql).contains("schemabinding")
        };
        let (stale, again): (Vec<&Object>, Vec<&Object>) = readers.into_iter().partition(is_free);

        let mut steps = Steps::default();
        for object in &self.model.objects {
            match change_of(object) {
                Some(Change::Create) => steps.create(site, object),
                Some(Change::Alter) => alter(object, &mut steps),
                // As it was, but in the place where the new views can use it.
                _ => again.iter().filter(|old| same_object(old, object)).for_each(|old| steps.create(site, old)),
            }
        }
        let is_known = |object: &&&Object| self.model.objects.iter().any(|wanted| same_object(wanted, object));
        for object in again.iter().filter(|object| !is_known(object) && change_of(object).is_none()) {
            steps.create(site, object);
        }
        for view in stale.iter().filter(|view| change_of(view).is_none()) {
            let name = literal(site.engine, &Value::Text(site.name(&view.name)));
            steps.finish.push(format!("EXEC sys.sp_refreshsqlmodule {name}"));
        }

        let gone: Vec<&Object> =
            self.target.objects.iter().filter(|object| change_of(object) == Some(Change::Drop)).collect();
        let is_dropped = |object: &&Object| {
            object.kind.is_view()
                && (trial.remade.contains(&object.name) || again.contains(object) || gone.contains(object))
        };
        // A view can only go after those that read it.
        let views = self.target.objects.iter().rev().filter(is_dropped).map(|object| site.drop(object));
        steps.unlink = views.chain(steps.unlink).collect();
        self.drop_tables(&gone, &mut steps);
        // Only CockroachDB keeps a table as long as a routine names it.
        let holds_table = |object: &Object| {
            let names = names(&object.sql, site.engine.dialect());
            let is_named = |other: &&Object| other.kind == Kind::Table && names.contains(&other.name.to_lowercase());
            site.engine == Engine::Cockroach && object.kind.is_routine() && gone.iter().any(is_named)
        };
        for object in gone.iter().rev().filter(|object| object.kind != Kind::Table && !object.kind.is_view()) {
            if holds_table(object) { &mut steps.unlink } else { &mut steps.clean }.push(site.drop(object));
        }
        self.free_keys(&gone, &mut steps);
        steps.into_statements(site)
    }

    /// The same as a script. Afterwards, the session looks into the usual schemas again.
    pub fn script(&self, is_chosen: impl Fn(usize) -> bool) -> String {
        let mut statements = self.migration(is_chosen);
        if self.model.engine.is_postgres_like() {
            let set = |sql: &String| Some(format!("RESET {}", sql.strip_prefix("SET ")?.split(' ').next()?));
            let reset: Vec<String> = statements.iter().filter_map(set).collect();
            statements.extend(reset);
        }
        if self.model.engine == Engine::SqlServer {
            return as_script(self.model.engine, &statements);
        }
        statements.iter().map(|sql| ended(self.model.engine, sql)).collect::<Vec<_>>().join("\n\n")
    }

    /// The views that look at a table or a view with other columns, or at one of these views. PostgreSQL
    /// would not let such a change pass.
    fn readers(&self, retyped: &HashSet<String>) -> Vec<&Object> {
        let engine = self.target.engine;
        if !(engine.is_postgres_like() || engine == Engine::SqlServer) || retyped.is_empty() {
            return Vec::new();
        }
        let objects = &self.target.objects;
        let needs = needs(objects, engine.dialect());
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

    /// A table can only go after those that refer to it. PostgreSQL finds that order by itself in a list, also
    /// for partitions and for tables that inherit from others.
    fn drop_tables(&self, gone: &[&Object], steps: &mut Steps) {
        let site = self.site();
        let mut left: Vec<&Object> = gone.iter().copied().filter(|object| object.kind == Kind::Table).collect();
        if site.engine.is_postgres_like() && !left.is_empty() {
            let names: Vec<String> = left.iter().map(|table| site.name(&table.name)).collect();
            steps.remove.push(format!("DROP TABLE {}", names.join(", ")));
            return;
        }
        let refers = |from: &Object, to: &Object| {
            let table = self.target.schema.tables.iter().find(|table| table.name == from.name);
            from.name != to.name
                && table.is_some_and(|table| table.foreign_keys.iter().any(|key| key.target_table == to.name))
        };
        while !left.is_empty() {
            let free = left.iter().position(|table| !left.iter().any(|other| refers(other, table)));
            let table = left.remove(free.unwrap_or(0));
            if free.is_none() && !site.engine.replaces_tables() {
                for other in left.iter().filter(|other| refers(other, table)) {
                    let keys = self.target.schema.tables.iter().filter(|known| known.name == other.name);
                    let keys = keys.flat_map(|known| &known.foreign_keys).filter(|key| key.target_table == table.name);
                    for key in keys {
                        steps.unlink.push(site.drop_foreign_key(&other.name, &key.name));
                    }
                }
            }
            steps.remove.push(site.drop(table));
        }
    }

    /// SQL Server holds on to a key as long as others refer to it, so those let go of it meanwhile.
    fn free_keys(&self, gone: &[&Object], steps: &mut Steps) {
        let site = self.site();
        for table in self.target.objects.iter().filter(|object| !gone.contains(object)) {
            let known = self.target.schema.tables.iter().find(|known| known.name == table.name);
            let refers = |part: &&Part| {
                let key = known.and_then(|known| known.foreign_keys.iter().find(|key| key.name == part.known_as()));
                key.is_some_and(|key| key.target_schema == site.schema && steps.unlocked.contains(&key.target_table))
            };
            let keys: Vec<&Part> = table.parts(PartKind::ForeignKey).filter(refers).collect();
            for part in keys {
                let drop = site.drop_foreign_key(&table.name, part.known_as());
                // If it is there already, the table itself changes and takes care of it.
                if !steps.unlink.contains(&drop) {
                    steps.unlink.push(drop);
                    steps.foreign_keys.extend(part.statement(&site.name(&table.name)));
                }
            }
        }
        // A foreign key can also need an index of the other table.
        let is_key = |sql: &String| site.engine == Engine::SqlServer && sql.starts_with("ALTER TABLE");
        let (keys, others): (Vec<String>, Vec<String>) =
            std::mem::take(&mut steps.unlink).into_iter().partition(is_key);
        steps.unlink = [keys, others].concat();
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

    /// Tables and views with other columns, or other types of them.
    retyped: HashSet<String>,
    /// Views that go away before the new version comes.
    remade: HashSet<String>,
    /// Tables that lose a key for a moment, or for good.
    unlocked: HashSet<String>,
    makes_routine: bool,
    /// By a new one of SQLite, which must not look after foreign keys meanwhile.
    replaces_table: bool,
    details: Vec<Detail>,
    problems: Vec<String>,
}

impl Steps {
    fn create(&mut self, site: Site, object: &Object) {
        self.build.push(object.sql.clone());
        self.makes_routine |= object.kind.is_routine();
        for part in &object.parts {
            self.add(site, object, part);
        }
    }

    /// Adds what did not come along with its object.
    fn add(&mut self, site: Site, object: &Object, part: &Part) {
        let Some(sql) = part.statement(&site.name(&object.name)) else { return };
        match part.kind {
            PartKind::ForeignKey => self.foreign_keys.push(sql),
            PartKind::Trigger | PartKind::Comment => self.finish.push(sql),
            PartKind::Counter => {}
            _ => self.link.push(sql),
        }
    }

    fn into_statements(self, Site { engine, schema }: Site) -> Vec<String> {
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
        let checks = (makes_routine && engine.is_postgres_like()).then(|| "SET check_function_bodies = off".to_owned());
        let [off, on] = [rebuild::KEYS_OFF, rebuild::KEYS_ON].map(|sql| replaces_table.then(|| sql.to_owned()));
        enter(engine, schema).into_iter().chain(checks).chain(off).chain(statements).chain(on).collect()
    }
}

// ----------------------------------------------------------------------------
// One object in two versions
// ----------------------------------------------------------------------------

struct Pair<'a> {
    site: Site<'a>,
    wanted: &'a Object,
    now: &'a Object,
    /// Of the wanted version, and of the one that is there.
    schemas: (&'a Schema, &'a Schema),
}

impl Pair<'_> {
    fn same(&self, a: &str, b: &str) -> bool {
        same_sql(a, b, self.site.engine.dialect())
    }

    fn same_definition(&self) -> bool {
        let Pair { wanted, now, .. } = *self;
        if self.site.engine == Engine::SqlServer && wanted.kind == Kind::Sequence {
            return sequence(&wanted.sql) == sequence(&now.sql);
        }
        self.same(&wanted.sql, &now.sql)
    }

    /// Finds what differs, and how to change it.
    fn compare(&self, steps: &mut Steps) {
        let Pair { site, wanted, now, .. } = *self;
        let engine = site.engine;
        let name = site.name(&wanted.name);
        // Its rights stay then. An index of a view would not.
        let can_alter = engine == Engine::SqlServer
            && returns_table(&wanted.sql) == returns_table(&now.sql)
            && now.parts(PartKind::Index).next().is_none();
        match wanted.kind {
            Kind::Table => return self.compare_table(steps),
            _ if self.same_definition() => {}
            Kind::View | Kind::Function | Kind::Procedure if can_alter => {
                steps.detail(Change::Alter, None, "definition");
                steps.build.push(tsql::as_alter(&wanted.sql));
                steps.retyped.insert(wanted.name.clone());
            }
            Kind::View | Kind::MaterializedView => {
                steps.detail(Change::Alter, None, "definition");
                // The old one is dropped first, with all that belongs to it.
                steps.create(site, wanted);
                steps.retyped.insert(wanted.name.clone());
                steps.remade.insert(wanted.name.clone());
                return;
            }
            Kind::Function | Kind::Procedure => {
                steps.detail(Change::Alter, None, "definition");
                // PostgreSQL can replace the body, but not the names of the arguments and what
                // comes back.
                let head = |sql: &str| sql.lines().take(2).map(str::to_owned).collect::<Vec<_>>();
                if !engine.is_postgres_like() || head(&wanted.sql) != head(&now.sql) {
                    steps.build.push(site.drop(now));
                }
                steps.create(site, wanted);
                return;
            }
            Kind::Sequence if engine == Engine::SqlServer => {
                steps.detail(Change::Alter, None, "options");
                let [(old_type, _), (new_type, options)] = [now, wanted].map(|object| sequence(&object.sql));
                if old_type == new_type {
                    let cycle = if options.ends_with(" CYCLE") { "" } else { " NO CYCLE" };
                    steps.build.push(format!("ALTER SEQUENCE {name} {options}{cycle}"));
                } else {
                    steps.no_statement(engine, &wanted.name);
                }
            }
            Kind::Sequence if engine == Engine::Oracle => {
                steps.detail(Change::Alter, None, "options");
                // Only what differs: the server refuses the limit that a new sequence already has.
                let [now, options] = [now, wanted].map(|object| oracle_sequence(&object.sql));
                let options: Vec<_> = options.into_iter().filter(|option| !now.contains(option)).collect();
                steps.build.push(format!("ALTER SEQUENCE {name} {}", options.join(" ")));
            }
            Kind::Type if engine == Engine::Oracle => {
                steps.detail(Change::Alter, None, "definition");
                steps.no_statement(engine, &wanted.name);
            }
            Kind::Sequence | Kind::Type if engine == Engine::DuckDb => {
                steps.detail(Change::Alter, None, "definition");
                steps.no_statement(engine, &wanted.name);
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
                        steps.no_statement(engine, &name);
                    }
                }
            }
        }
        self.compare_parts_apart(steps, false, &HashSet::new());
    }

    /// The columns that SQL Server only changes while nothing uses them, in small letters. In MySQL, those that
    /// have to be made again, as a value that is computed cannot begin or stop to be stored.
    fn moved_columns(&self) -> HashSet<String> {
        if self.site.engine == Engine::Mysql {
            let is_moved =
                |part: &&Part| self.find(part, self.wanted).is_some_and(|new| is_virtual(new) != is_virtual(part));
            return self.now.parts(PartKind::Column).filter(is_moved).map(|part| part.name.to_lowercase()).collect();
        }
        if self.site.engine != Engine::SqlServer {
            return HashSet::new();
        }
        let columns = || self.now.parts(PartKind::Column);
        let is_kept = |part: &&Part| self.find(part, self.wanted).is_some_and(|new| self.same(&new.sql, &part.sql));
        let mut moved: HashSet<String> =
            columns().filter(|part| !is_kept(part)).map(|part| part.name.to_lowercase()).collect();
        let is_computed = |part: &&Part| self.infos(&part.name).is_some_and(|(_, now)| now.generated);
        let computed = columns().filter(is_computed).filter(|part| self.uses(part, &moved));
        let computed: Vec<String> = computed.map(|part| part.name.to_lowercase()).collect();
        moved.extend(computed);
        moved
    }

    /// It rather finds too many: a column can have the name of an index.
    fn uses(&self, part: &Part, columns: &HashSet<String>) -> bool {
        !columns.is_empty() && !names(&part.sql, self.site.engine.dialect()).is_disjoint(columns)
    }

    fn compare_table(&self, steps: &mut Steps) {
        let engine = self.site.engine;
        let moved = self.moved_columns();
        let mut clauses = Vec::new();
        self.compare_keys(steps, &mut clauses, &moved);
        self.compare_columns(steps, &mut clauses, &moved);
        let is_key = |part: &&Part| matches!(part.kind, PartKind::Key | PartKind::Check | PartKind::Index);
        let inside = |part: &&Part| is_key(part) && part.place != Place::Apart;
        for part in self.wanted.parts.iter().filter(inside) {
            let stays = |now: &Part| self.same(&part.sql, &now.sql) && !self.uses(now, &moved);
            if !self.find(part, self.now).is_some_and(stays) && !engine.replaces_tables() {
                // In CockroachDB, both have to be one step.
                let old = self.now.parts(PartKind::Key).find(|old| is_primary(old) && is_primary(part));
                let old = old.filter(|_| engine == Engine::Cockroach);
                let drop = old.map(|old| format!("DROP CONSTRAINT {}, ", identifier(engine, old.known_as())));
                clauses.push(format!("{}ADD {}", drop.unwrap_or_default(), part.sql));
            }
        }
        self.compare_options(steps, &mut clauses);
        let is_replaced = engine.replaces_tables() && self.needs_new_table();
        if is_replaced {
            clauses.clear();
            self.replace_table(steps);
        }
        // All at once where that is possible, as a numbered column and its key need each other in MySQL.
        steps.build.extend(alter_table(engine, &self.site.name(&self.wanted.name), &clauses));
        self.compare_parts_apart(steps, is_replaced, &moved);
    }

    /// The columns of both versions, if the explorer knows them.
    fn tables(&self) -> Option<(&Table, &Table)> {
        let find = |schema: &'_ Schema| schema.tables.iter().position(|table| table.name == self.wanted.name);
        let (wanted, now) = self.schemas;
        Some((&wanted.tables[find(wanted)?], &now.tables[find(now)?]))
    }

    /// A column as it should be, and as it is.
    fn infos(&self, column: &str) -> Option<(&ColumnInfo, &ColumnInfo)> {
        let (wanted, now) = self.tables()?;
        let find = |table: &'_ Table| table.columns.iter().position(|info| info.name == column);
        Some((&wanted.columns[find(wanted)?], &now.columns[find(now)?]))
    }

    /// Whether there is no statement for a change of the table. A virtual table of SQLite has to stay as it is.
    fn needs_new_table(&self) -> bool {
        let Some((wanted, now)) = self.tables() else { return false };
        let is_duckdb = self.site.engine == Engine::DuckDb;
        if !is_duckdb && (rebuild::is_virtual(&self.wanted.sql) || rebuild::is_virtual(&self.now.sql)) {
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
        // DuckDB drops no column of a table with an index, also if it is not in it.
        let has_index = is_duckdb && now.indexes.iter().any(|index| !index.constraint);
        let can_be_added = if is_duckdb { rebuild::duckdb::can_be_added } else { rebuild::can_be_added };
        let keys = now.foreign_keys.iter().map(|key| &key.columns);
        let keys = keys.chain(now.indexes.iter().filter(|index| index.constraint).map(|index| &index.columns));
        changes(self.wanted, self.now)
            || changes(self.now, self.wanted)
            || added.into_iter().any(|column| !can_be_added(column))
            || has_index && now.columns.iter().any(|column| !has(wanted, &column.name))
            || keys.flatten().any(|column| !has(wanted, column))
    }

    fn replace_table(&self, steps: &mut Steps) {
        let Some((wanted, now)) = self.tables() else { return };
        let is_computed = |name: &str| wanted.columns.iter().any(|column| column.name == name && column.generated);
        let is_kept = |name: &&str| wanted.columns.iter().any(|column| column.name == *name) && !is_computed(name);
        let copied: Vec<&str> = now.columns.iter().map(|column| column.name.as_str()).filter(is_kept).collect();
        if self.site.engine == Engine::DuckDb {
            let name = self.site.name(&now.name);
            let copied: Vec<(&str, &str)> = copied.into_iter().map(|name| (name, name)).collect();
            let table = (name.as_str(), name.as_str());
            steps.build.extend(rebuild::duckdb::replace_table(table, &self.wanted.sql, &now.columns, &copied));
            return;
        }
        let schema = &self.schemas.1.name;
        steps.build.extend(rebuild::replace_table(schema, &now.name, &self.wanted.sql, &now.columns, &copied));
        steps.replaces_table = true;
    }

    fn find<'a>(&self, part: &Part, object: &'a Object) -> Option<&'a Part> {
        object.parts.iter().find(|other| (other.kind, &other.name) == (part.kind, &part.name))
    }

    /// Keys, checks and indexes that are a part of the table. This takes away the old ones.
    fn compare_keys(&self, steps: &mut Steps, clauses: &mut Vec<String>, moved: &HashSet<String>) {
        let engine = self.site.engine;
        let is_key = |part: &&Part| {
            let kind = matches!(part.kind, PartKind::Key | PartKind::Check | PartKind::Index);
            // These have no statement for a foreign key either.
            (kind || part.kind == PartKind::ForeignKey && engine.replaces_tables()) && part.place != Place::Apart
        };
        for part in self.now.parts.iter().filter(is_key) {
            if self.stays(steps, part, moved) {
                continue;
            }
            if engine == Engine::SqlServer && part.kind == PartKind::Key {
                steps.unlocked.insert(self.now.name.clone());
            }
            let name = identifier(engine, part.known_as());
            clauses.extend(match (engine, part.kind) {
                (Engine::Sqlite | Engine::DuckDb, _) => None,
                (Engine::Mysql, PartKind::Key) => Some("DROP PRIMARY KEY".into()),
                (Engine::Cockroach, _) if is_primary(part) => {
                    if !self.wanted.parts(PartKind::Key).any(is_primary) {
                        steps.no_statement(engine, part.known_as());
                    }
                    None
                }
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

    /// Tells what differs in a part that is there. Even without a difference, it can be in the way of a
    /// column and has to be made again.
    fn stays(&self, steps: &mut Steps, part: &Part, moved: &HashSet<String>) -> bool {
        match self.find(part, self.wanted) {
            Some(wanted) if self.same(&wanted.sql, &part.sql) => return !self.uses(part, moved),
            Some(wanted) => steps.detail(Change::Alter, Some(part.kind), describe_change(part, wanted)),
            None => steps.detail(Change::Drop, Some(part.kind), describe(part)),
        }
        false
    }

    fn compare_columns(&self, steps: &mut Steps, clauses: &mut Vec<String>, moved: &HashSet<String>) {
        let engine = self.site.engine;
        // A default there is an object of its own, and holds on to the column.
        let drop_column = |name: &str| {
            let default = self.tables().and_then(|(_, now)| now.columns.iter().find(|info| info.name == name));
            let default = default.and_then(|info| info.default_name.as_ref()).filter(|_| engine == Engine::SqlServer);
            let default = default.map(|default| format!("CONSTRAINT {}, ", identifier(engine, default)));
            format!("DROP {}COLUMN {}", default.unwrap_or_default(), identifier(engine, name))
        };
        // SQL Server computes from columns that may not change meanwhile, so these go first and come last.
        let info = |table: &Table, name: &str| table.columns.iter().find(|info| info.name == name).cloned();
        let is_computed = |name: &str| {
            let versions = self.tables().map(|(wanted, now)| [info(wanted, name), info(now, name)]);
            engine == Engine::SqlServer && versions.into_iter().flatten().flatten().any(|info| info.generated)
        };
        let start = clauses.len();
        let (mut first, mut last) = (Vec::new(), Vec::new());
        for part in self.now.parts(PartKind::Column) {
            if self.find(part, self.wanted).is_none() {
                steps.detail(Change::Drop, Some(part.kind), describe(part));
                steps.retyped.insert(self.now.name.clone());
                if engine == Engine::Cockroach {
                    // The key can only let go of it when there is another one.
                    let table = self.site.name(&self.now.name);
                    steps.clean.extend(alter_table(engine, &table, &[drop_column(&part.name)]));
                    continue;
                }
                if is_computed(&part.name) { &mut first } else { &mut *clauses }.push(drop_column(&part.name));
            }
        }
        let columns: Vec<&Part> = self.wanted.parts(PartKind::Column).collect();
        let place = |index: usize| match (index.checked_sub(1), engine) {
            (_, Engine::Postgres | Engine::Cockroach | Engine::Oracle | Engine::Sqlite | Engine::DuckDb) => {
                String::new()
            }
            (None, _) => " FIRST".into(),
            (Some(_), _) if index == columns.len() - 1 => String::new(),
            (Some(before), _) => format!(" AFTER {}", identifier(engine, &columns[before].name)),
        };
        for (index, part) in columns.iter().enumerate() {
            let name = identifier(engine, &part.name);
            let Some(now) = self.find(part, self.now) else {
                steps.detail(Change::Create, Some(part.kind), describe(part));
                if engine == Engine::SqlServer {
                    // For the views that read all columns.
                    steps.retyped.insert(self.now.name.clone());
                    if is_computed(&part.name) { &mut last } else { &mut *clauses }.push(format!("ADD {}", part.sql));
                    continue;
                }
                let word = if engine == Engine::Oracle { "" } else { "COLUMN " };
                clauses.push(format!("ADD {word}{}{}", part.sql, place(index)));
                continue;
            };
            let is_same = self.same(&part.sql, &now.sql);
            if is_same && !moved.contains(&part.name.to_lowercase()) {
                continue;
            }
            if !is_same {
                steps.detail(Change::Alter, Some(part.kind), describe_change(now, part));
            }
            match engine {
                // This gets a new table.
                Engine::Sqlite | Engine::DuckDb => {}
                Engine::Redshift | Engine::ClickHouse | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => {
                    unreachable!("their schemas cannot be compared")
                }
                Engine::SqlServer => {
                    steps.retyped.insert(self.now.name.clone());
                    if is_computed(&part.name) {
                        first.push(drop_column(&part.name));
                        last.push(format!("ADD {}", part.sql));
                        continue;
                    }
                    let Some((wanted, before)) = self.infos(&part.name) else { continue };
                    let changes = mssql_changes(before, wanted);
                    // Only a new column can be numbered, for example.
                    if before.identity != wanted.identity || changes.is_empty() {
                        steps.no_statement(engine, &part.name);
                    } else {
                        clauses.extend(changes);
                    }
                }
                Engine::Oracle => {
                    steps.retyped.insert(self.now.name.clone());
                    let Some((wanted, before)) = self.infos(&part.name) else { continue };
                    let changes = oracle::changes(before, wanted);
                    // Only a new column can be numbered or computed.
                    if changes.is_empty() || wanted.identity && !before.identity || wanted.generated != before.generated
                    {
                        steps.no_statement(engine, &part.name);
                    } else {
                        clauses.extend(changes);
                    }
                }
                Engine::Mysql if moved.contains(&part.name.to_lowercase()) => {
                    clauses.push(drop_column(&part.name));
                    clauses.push(format!("ADD COLUMN {}{}", part.sql, place(index)));
                }
                Engine::Mysql => clauses.push(format!("MODIFY COLUMN {}", part.sql)),
                Engine::Postgres | Engine::Cockroach => {
                    if let Some((wanted, before)) = self.infos(&part.name) {
                        if before.type_name != wanted.type_name || before.generated || wanted.generated {
                            steps.retyped.insert(self.now.name.clone());
                        }
                        self.compare_numbers(steps, before, wanted);
                        clauses.extend(postgres_column_changes(&name, before, wanted, part, now));
                    }
                }
            }
        }
        clauses.splice(start..start, first);
        clauses.append(&mut last);
    }

    /// The numbers for new rows can come from the column itself or from a sequence.
    fn compare_numbers(&self, steps: &mut Steps, before: &ColumnInfo, wanted: &ColumnInfo) {
        let engine = self.site.engine;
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
        if self.site.engine.replaces_tables() && self.needs_new_table() {
            return;
        }
        if self.site.engine != Engine::Mysql {
            steps.problems.push(format!("The options of {} can only be set for a new table", self.wanted.name));
            return;
        }
        // The new one only counts for new columns. Those without one of their own look the same before and after.
        let letters = |options: &str| {
            let words = options.split_whitespace().map(str::to_uppercase);
            words.filter(|word| word.starts_with("CHARSET=") || word.starts_with("COLLATE=")).collect::<Vec<_>>()
        };
        if letters(&now) != letters(&wanted) {
            let is_text = |part: &&Part| {
                let info = self.infos(&part.name).map(|(wanted, _)| wanted.type_name.to_lowercase());
                info.is_some_and(|name| ["char", "text", "enum", "set"].iter().any(|word| name.contains(word)))
            };
            let stays = |part: &&Part| self.find(part, self.now).is_some_and(|now| self.same(&part.sql, &now.sql));
            let columns = self.wanted.parts(PartKind::Column).filter(is_text).filter(stays);
            clauses.extend(columns.map(|part| format!("MODIFY COLUMN {}", part.sql)));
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
    fn compare_parts_apart(&self, steps: &mut Steps, is_new: bool, moved: &HashSet<String>) {
        let (site, engine) = (self.site, self.site.engine);
        let is_apart = |part: &&Part| part.place != Place::Inside && part.kind != PartKind::Counter;
        let is_apart =
            |part: &&Part| is_apart(part) && (part.place == Place::Apart || part.kind == PartKind::ForeignKey);
        let object = site.name(&self.now.name);
        let in_the_way =
            |part: &Part| matches!(part.kind, PartKind::Index | PartKind::ForeignKey) && self.uses(part, moved);
        let none = HashSet::new();
        for part in self.now.parts.iter().filter(is_apart) {
            if self.stays(steps, part, if in_the_way(part) { moved } else { &none }) {
                continue;
            }
            let name = identifier(engine, &part.name);
            let sql = match part.kind {
                PartKind::ForeignKey => site.drop_foreign_key(&self.now.name, part.known_as()),
                PartKind::Index if engine == Engine::SqlServer => {
                    if part.sql.starts_with("CREATE UNIQUE") {
                        steps.unlocked.insert(self.now.name.clone());
                    }
                    format!("DROP INDEX {name} ON {object}")
                }
                // It can stand for a constraint, which only goes this way.
                PartKind::Index if engine == Engine::Cockroach => format!("DROP INDEX {object}@{name} CASCADE"),
                PartKind::Index => format!("DROP INDEX {name}"),
                PartKind::Trigger if engine.is_postgres_like() || engine == Engine::DuckDb => {
                    format!("DROP TRIGGER {name} ON {object}")
                }
                PartKind::Trigger => format!("DROP TRIGGER {}", site.name(&part.name)),
                PartKind::Comment if engine == Engine::SqlServer => {
                    let column = (!part.name.is_empty()).then_some(part.name.as_str());
                    if column.is_some_and(|column| !self.has_column(column)) {
                        continue;
                    }
                    let kind = if self.now.kind.is_view() { "VIEW" } else { "TABLE" };
                    let Some(sql) = mssql_comment(site.schema, (kind, &self.now.name), column, &part.sql, "") else {
                        continue;
                    };
                    sql
                }
                // The new one replaces it.
                _ if self.find(part, self.wanted).is_some() => continue,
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
            if is_new || now.is_none_or(|now| !self.same(&now.sql, &part.sql) || in_the_way(now)) {
                steps.add(site, self.wanted, part);
            }
        }
    }

    fn has_column(&self, name: &str) -> bool {
        // The columns of a view are not among its parts.
        self.wanted.kind.is_view() || self.wanted.parts(PartKind::Column).any(|column| column.name == name)
    }
}

impl Steps {
    fn no_statement(&mut self, engine: Engine, name: &str) {
        self.problems.push(format!("{} has no statement that changes {name} like this", engine.label()));
    }

    fn detail(&mut self, change: Change, part: Option<PartKind>, text: impl Into<String>) {
        self.details.push(Detail { change, part, text: text.into() });
    }
}

fn is_primary(part: &Part) -> bool {
    part.sql.contains("PRIMARY KEY")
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
// SQL Server
// ----------------------------------------------------------------------------

/// The name with the type, and the options. The number that a sequence started with changes whenever it
/// starts again, so it is data and left out here.
fn sequence(sql: &str) -> (&str, &str) {
    let (head, rest) = sql.split_once(" START WITH ").unwrap_or((sql, ""));
    (head, rest.split_once(' ').map_or("", |(_, options)| options))
}

/// The options of a sequence of Oracle, also those that its definition leaves out.
fn oracle_sequence(sql: &str) -> Vec<String> {
    let words: Vec<&str> = sql.split(' ').collect();
    let with_value = |name: &str| {
        let place = words.iter().position(|word| *word == name)?;
        Some(format!("{name} {}", words.get(place + 1)?))
    };
    let either = |name: &str| if words.contains(&name) { name.to_owned() } else { format!("NO{name}") };
    let values = ["INCREMENT", "MINVALUE", "MAXVALUE", "CACHE"].map(|name| match name {
        "INCREMENT" => with_value("BY").map(|by| format!("INCREMENT {by}")),
        "CACHE" => with_value("CACHE").or(Some("NOCACHE".into())),
        _ => with_value(name),
    });
    values.into_iter().flatten().chain(["CYCLE", "ORDER"].map(either)).collect()
}

/// A function cannot change between giving one value and giving rows. There are two ways to give rows, and
/// between those it cannot change either.
fn returns_table(sql: &str) -> Option<bool> {
    let tokens = words(sql, Dialect::TSql);
    let is =
        |index: usize, word: &str| tokens.get(index).is_some_and(|token| sql[token.range()].eq_ignore_ascii_case(word));
    let returns = (0..tokens.len()).find(|index| is(*index, "RETURNS"))?;
    let has_name = tokens.get(returns + 1).is_some_and(|token| token.kind == TokenKind::Param);
    is(returns + 1 + usize::from(has_name), "TABLE").then_some(has_name)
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
    let counting = counting(&wanted_part.sql).map(|options| format!(" ({options})")).unwrap_or_default();
    let as_wanted = |sql: String| {
        let wanted = format!("ADD GENERATED {how} AS IDENTITY{counting}");
        sql.replace("ADD GENERATED BY DEFAULT AS IDENTITY", &wanted)
    };
    let changes = postgres_changes(before, wanted).into_iter().filter(|sql| !sql.ends_with("DROP IDENTITY"));
    let mut clauses: Vec<String> = changes.map(as_wanted).collect();
    if before.identity && wanted.identity && always(now_part) != always(wanted_part) {
        clauses.push(format!("ALTER COLUMN {name} SET GENERATED {how}"));
    }
    if before.identity && wanted.identity {
        let changes = counting_changes(&now_part.sql, &wanted_part.sql);
        if !changes.is_empty() {
            clauses.push(format!("ALTER COLUMN {name} {}", changes.join(" ")));
        }
    }
    clauses
}

/// How an identity column counts, where that is not as usual.
fn counting(sql: &str) -> Option<&str> {
    sql.split_once(" AS IDENTITY (")?.1.split(')').next()
}

fn counting_changes(now: &str, wanted: &str) -> Vec<String> {
    let option = |sql: &str, name: &str| {
        let (_, value) = counting(sql)?.split_once(name)?;
        Some(format!("{name}{}", value.split(' ').next().unwrap_or_default()))
    };
    let usual = [
        ("INCREMENT BY ", "INCREMENT BY 1"),
        ("MINVALUE ", "NO MINVALUE"),
        ("MAXVALUE ", "NO MAXVALUE"),
        ("START WITH ", "START WITH 1"),
        ("CACHE ", "CACHE 1"),
        ("CYCLE", "NO CYCLE"),
    ];
    let changed = usual.into_iter().filter(|(name, _)| option(now, name) != option(wanted, name));
    changed.map(|(name, usual)| format!("SET {}", option(wanted, name).unwrap_or_else(|| usual.to_owned()))).collect()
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
