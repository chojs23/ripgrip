use std::{
    collections::{BTreeMap, BTreeSet, HashMap, btree_map::Entry},
    mem,
};

use serde::{Deserialize, Serialize};

use crate::{
    DbError, Engine, ErrorKind, NamePattern, Other, Result, Value, clickhouse, oracle, others, redshift,
    table_notes::VirtualKeys,
};

/// The structure of a database, loaded once per connection and on refresh.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    pub schemas: Vec<Schema>,
    /// The names of those that are only loaded for somebody who asks for them: the schemas of the server itself, and
    /// in MySQL also those next to the one that the data source names.
    pub left_out: Vec<String>,
    /// The names of others that are not loaded, as the user does not want to see them.
    pub hidden: Vec<String>,
    /// The schema that unqualified names resolve to.
    pub default_schema: Option<String>,
    /// The databases on the server, starting with this one. Empty for engines where one
    /// connection sees them all.
    pub databases: Vec<String>,
    /// Those of them that belong to the server itself.
    pub server_databases: BTreeSet<String>,
    /// How many keys the databases of a Redis server hold. It has nothing else in here.
    pub key_counts: BTreeMap<String, u64>,
    /// MariaDB says that it is MySQL until one asks for its version.
    pub is_mariadb: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Schema {
    pub name: String,
    pub tables: Vec<Table>,
    pub routines: Vec<Routine>,
    pub others: Vec<Other>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TableKind {
    Table,
    View,
    MaterializedView,
    ForeignTable,
}

impl TableKind {
    pub fn is_view(self) -> bool {
        matches!(self, TableKind::View | TableKind::MaterializedView)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub name: String,
    pub kind: TableKind,
    pub comment: Option<String>,
    pub columns: Vec<ColumnInfo>,
    pub indexes: Vec<Index>,
    pub foreign_keys: Vec<ForeignKey>,
    /// Its columns and indexes are not known yet, see [`Depth`].
    pub is_brief: bool,
    /// Empty in a catalog. See [`Session::details`](crate::Session::details).
    pub checks: Vec<Check>,
    /// Those that only the user knows. The database does not have them, so nothing that writes or compares structure
    /// may use them. [`Self::relations`] is for everything that only reads.
    pub virtual_keys: Vec<ForeignKey>,
    /// How ClickHouse keeps the rows, as SQL for an `ORDER BY`. Without one, it returns them in another order each time,
    /// so that a row could be on two pages and another one on none.
    pub sorted_by: Option<String>,
}

impl Table {
    pub fn new(name: &str, kind: TableKind) -> Self {
        Self {
            name: name.to_owned(),
            kind,
            comment: None,
            columns: Vec::new(),
            indexes: Vec::new(),
            foreign_keys: Vec::new(),
            is_brief: false,
            checks: Vec::new(),
            virtual_keys: Vec::new(),
            sorted_by: None,
        }
    }

    /// Everything that leads from here to rows of other tables, whether the database knows about it or not.
    pub fn relations(&self) -> impl Iterator<Item = &ForeignKey> {
        self.foreign_keys.iter().chain(&self.virtual_keys)
    }

    /// Whether this is another name for the number that SQLite gives each row.
    pub(crate) fn is_row_id(&self, engine: Engine, column: &ColumnInfo) -> bool {
        let is_only_key = self.columns.iter().filter(|column| column.primary_key).count() == 1;
        let is_integer = column.type_name.eq_ignore_ascii_case("integer");
        engine == Engine::Sqlite && column.primary_key && is_only_key && is_integer
    }

    /// Whether the database makes up a key here for a new row.
    pub(crate) fn makes_up(&self, engine: Engine, column: &ColumnInfo) -> bool {
        let makes_keys = |default: &String| {
            let default = default.to_ascii_lowercase();
            ["nextval(", "uuid", "rowid", "newid("].iter().any(|word| default.contains(word))
        };
        column.identity || self.is_row_id(engine, column) || column.default.as_ref().is_some_and(makes_keys)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ColumnInfo {
    pub name: String,
    pub type_name: String,
    pub not_null: bool,
    pub primary_key: bool,
    /// The database computes the value, so it cannot be edited.
    pub generated: bool,
    /// As SQL.
    pub default: Option<String>,
    pub comment: Option<String>,
    /// The database numbers new rows with this column.
    pub identity: bool,
    /// What a statement that sets the type has to repeat, as SQL: a collation of its
    /// own, in SQL Server the rule that masks it, and in MySQL also `SRID` and `ON UPDATE`.
    /// The column would lose it otherwise.
    pub attributes: Option<String>,
    /// The condition of a `CHECK` that MariaDB keeps with the column, and that it would lose as well.
    pub check: Option<String>,
    /// SQL Server gives each default a name, and only by this name can it go away.
    pub default_name: Option<String>,
    /// Somebody chose this name. The server makes up the others, and a new one each time.
    pub default_is_named: bool,
}

impl ColumnInfo {
    /// Whether each new row gets the next number here, from an identity or a sequence.
    pub fn is_numbered(&self) -> bool {
        let takes_next = |default: &String| {
            let default = default.to_ascii_lowercase();
            ["nextval(", ".nextval", "next value for ", "unique_rowid("].iter().any(|word| default.contains(word))
        };
        self.identity || self.default.as_ref().is_some_and(takes_next)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Index {
    pub name: String,
    pub unique: bool,
    /// Belongs to a primary key or a unique constraint, and ends together with it.
    pub constraint: bool,
    /// Only holds some of the rows, or only the start of a text.
    pub partial: bool,
    pub columns: Vec<String>,
    /// Empty in a catalog. See [`Session::details`](crate::Session::details).
    pub details: IndexDetails,
}

/// What takes a look at the definition of an index.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexDetails {
    /// Such as `gin` or `CLUSTERED`. Empty for the usual kind.
    pub method: String,
    /// Columns whose values are only stored with the others.
    pub include: Vec<String>,
    /// Which rows are in it, as SQL.
    pub filter: String,
    /// The rest of its definition.
    pub options: String,
    pub comment: String,
}

/// A condition for every row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub condition: String,
    /// Such as `NOT VALID`.
    pub options: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ForeignKey {
    pub name: String,
    pub columns: Vec<String>,
    pub target_schema: String,
    pub target_table: String,
    pub target_columns: Vec<String>,
    /// The usual ones in a catalog. See [`Session::details`](crate::Session::details).
    #[serde(skip)]
    pub rules: KeyRules,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct KeyRules {
    pub on_delete: OnChange,
    pub on_update: OnChange,
    pub deferral: Deferral,
    /// The rest of its definition, such as `MATCH FULL`.
    pub options: String,
}

/// What happens to a row when the one that it refers to goes away or gets another key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum OnChange {
    #[default]
    NoAction,
    Restrict,
    Cascade,
    SetNull,
    SetDefault,
}

impl OnChange {
    pub const ALL: [Self; 5] = [Self::NoAction, Self::Restrict, Self::Cascade, Self::SetNull, Self::SetDefault];

    pub fn sql(self) -> &'static str {
        match self {
            Self::NoAction => "NO ACTION",
            Self::Restrict => "RESTRICT",
            Self::Cascade => "CASCADE",
            Self::SetNull => "SET NULL",
            Self::SetDefault => "SET DEFAULT",
        }
    }
}

/// When a foreign key is checked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Deferral {
    #[default]
    Never,
    /// With each statement, but a transaction can wait until it ends.
    Immediate,
    Deferred,
}

impl Deferral {
    pub const ALL: [Self; 3] = [Self::Never, Self::Immediate, Self::Deferred];

    pub fn sql(self) -> &'static str {
        match self {
            Self::Never => "NOT DEFERRABLE",
            Self::Immediate => "DEFERRABLE",
            Self::Deferred => "DEFERRABLE INITIALLY DEFERRED",
        }
    }
}

impl ForeignKey {
    /// Whether both lead from the same columns to the same rows, whatever they are called.
    pub fn is_like(&self, other: &ForeignKey) -> bool {
        let same =
            |a: &[String], b: &[String]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.eq_ignore_ascii_case(b));
        // SQLite does not say which columns `REFERENCES customers` means.
        let is_open = self.target_columns.is_empty() || other.target_columns.is_empty();
        same(&self.columns, &other.columns)
            && self.target_schema.eq_ignore_ascii_case(&other.target_schema)
            && self.target_table.eq_ignore_ascii_case(&other.target_table)
            && (is_open || same(&self.target_columns, &other.target_columns))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routine {
    pub name: String,
    /// Such as `a integer, OUT b text`.
    pub arguments: String,
    pub kind: RoutineKind,
    /// Stands in `FROM`, and nowhere else. Only SQL Server tells such functions apart.
    pub is_table: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoutineKind {
    Function,
    Procedure,
}

impl RoutineKind {
    pub(crate) fn keyword(self) -> &'static str {
        match self {
            Self::Function => "FUNCTION",
            Self::Procedure => "PROCEDURE",
        }
    }
}

/// How much of a database is loaded at once.
///
/// The columns take almost all of the time: of 20,000 tables in PostgreSQL, everything is there after 3.6 seconds, but
/// their names and foreign keys after 0.3. One table then takes 0.03.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Depth {
    /// Everything, unless there are too many tables for that.
    #[default]
    Automatic,
    /// The tables are [brief](Table::is_brief) until somebody needs one of them.
    Names,
    Everything,
}

impl Depth {
    pub const ALL: [Self; 3] = [Self::Automatic, Self::Names, Self::Everything];

    /// Up to this number of tables, [`Self::Automatic`] loads everything. In PostgreSQL that takes a second. MongoDB
    /// has to answer twice for each collection.
    pub fn limit(engine: Engine) -> usize {
        if engine == Engine::MongoDb { 500 } else { 5000 }
    }
}

/// What [`Session::introspect_with`](crate::Session::introspect_with) loads.
#[derive(Debug, Clone)]
pub struct Wanted {
    /// Those that are left out unless somebody asks for them.
    pub more: BTreeSet<String>,
    /// Those that would be loaded otherwise.
    pub hidden: BTreeSet<String>,
    /// Which of those that are usually loaded.
    pub shown: NamePattern,
    /// Those that are loaded although `shown` leaves them out, as somebody works with them.
    pub used: BTreeSet<String>,
    /// Nothing but these.
    pub only: Option<BTreeSet<String>>,
    /// Nothing but the tables with these names, each with everything. Some drivers load the others as well.
    pub tables: Option<BTreeSet<String>>,
    pub depth: Depth,
    /// The schemas that come with everything in any case.
    pub full: BTreeSet<String>,
}

/// All that somebody usually wants to see, with everything about it.
impl Default for Wanted {
    fn default() -> Self {
        Self {
            more: BTreeSet::new(),
            hidden: BTreeSet::new(),
            shown: NamePattern::default(),
            used: BTreeSet::new(),
            only: None,
            tables: None,
            depth: Depth::Everything,
            full: BTreeSet::new(),
        }
    }
}

impl Wanted {
    pub fn with(more: &str) -> Self {
        Self { more: BTreeSet::from([more.to_owned()]), ..Self::default() }
    }

    pub fn only(schema: &str) -> Self {
        Self { only: Some(BTreeSet::from([schema.to_owned()])), ..Self::default() }
    }

    /// The schemas whose tables come with everything. `counts` are the tables of each, and `many` are too many.
    pub(crate) fn in_full(
        &self,
        counts: &BTreeMap<String, usize>,
        default: Option<&str>,
        many: usize,
    ) -> BTreeSet<String> {
        let fits = counts.values().sum::<usize>() <= many;
        let is_full = |name: &str, count: usize| match self.depth {
            _ if self.tables.is_some() || self.full.contains(name) => true,
            Depth::Everything => true,
            Depth::Names => false,
            // The one that somebody works in is worth more time than the others.
            Depth::Automatic => fits || default == Some(name) && count <= many,
        };
        counts.iter().filter(|(name, count)| is_full(name, **count)).map(|(name, _)| name.clone()).collect()
    }

    /// `is_own` for one that is usually loaded.
    pub(crate) fn has(&self, name: &str, is_own: bool) -> bool {
        match &self.only {
            Some(only) => only.contains(name),
            None => {
                let is_shown = || self.shown.matches(name) || self.used.contains(name);
                (is_own && is_shown() || self.more.contains(name)) && !self.hidden.contains(name)
            }
        }
    }
}

impl Catalog {
    /// Takes over what has been loaded for [`Wanted::only`]. Some of these can be gone.
    pub fn replace_schemas(&mut self, names: &BTreeSet<String>, loaded: Catalog) {
        for list in [&mut self.left_out, &mut self.hidden] {
            list.retain(|name| !names.contains(name));
        }
        let has = |schema: &Schema| loaded.schemas.iter().any(|new| new.name == schema.name);
        self.schemas.retain(|schema| !names.contains(&schema.name) || has(schema));
        for new in loaded.schemas.into_iter().filter(|schema| names.contains(&schema.name)) {
            match self.schemas.iter().position(|old| old.name == new.name) {
                Some(place) => self.schemas[place] = new,
                None => {
                    let place = self.schemas.iter().position(|other| other.name > new.name);
                    self.schemas.insert(place.unwrap_or(self.schemas.len()), new);
                }
            }
        }
    }

    /// Takes over what has been loaded for [`Wanted::tables`]. Some of these can be gone.
    pub fn replace_tables(&mut self, wanted: &BTreeSet<(String, String)>, loaded: Catalog) {
        for schema in &mut self.schemas {
            let names: BTreeSet<&str> =
                wanted.iter().filter(|(own, _)| *own == schema.name).map(|(_, table)| table.as_str()).collect();
            let Some(new) = loaded.schemas.iter().find(|new| new.name == schema.name && !names.is_empty()) else {
                continue;
            };
            let is_wanted = |name: &str| names.contains(name);
            schema.tables.retain(|table| !is_wanted(&table.name));
            schema.tables.extend(new.tables.iter().filter(|table| is_wanted(&table.name)).cloned());
            schema.tables.sort_by(|a, b| a.name.cmp(&b.name));
            schema.others.retain(|other| !is_wanted(&other.table));
            schema.others.extend(new.others.iter().filter(|other| is_wanted(&other.table)).cloned());
            others::sort(&mut schema.others);
        }
    }

    /// Those that are only [brief](Table::is_brief), with their schemas.
    pub fn brief_tables(&self) -> impl Iterator<Item = (&Schema, &Table)> {
        let all = self.schemas.iter().flat_map(|schema| schema.tables.iter().map(move |table| (schema, table)));
        all.filter(|(_, table)| table.is_brief)
    }

    /// Keeps the columns and indexes that `known` has of tables that are only [brief](Table::is_brief) here. Returns
    /// these tables, as they can have changed since.
    pub fn keep_details(&mut self, known: &Catalog) -> BTreeSet<(String, String)> {
        let mut kept = BTreeSet::new();
        for schema in &mut self.schemas {
            let old = known.schemas.iter().filter(|old| old.name == schema.name).flat_map(|old| &old.tables);
            let old: HashMap<&str, &Table> =
                old.filter(|table| !table.is_brief).map(|table| (table.name.as_str(), table)).collect();
            for table in schema.tables.iter_mut().filter(|table| table.is_brief) {
                let Some(old) = old.get(table.name.as_str()) else { continue };
                (table.columns, table.indexes) = (old.columns.clone(), old.indexes.clone());
                table.is_brief = false;
                kept.insert((schema.name.clone(), table.name.clone()));
            }
        }
        kept
    }

    pub fn schema(&self, name: &str) -> Option<&Schema> {
        named(&self.schemas, |schema| &schema.name, name)
    }

    /// Everything that a session can go into, whether it is loaded or not.
    pub fn schema_names(&self) -> impl Iterator<Item = &String> {
        self.schemas.iter().map(|schema| &schema.name).chain(&self.hidden).chain(&self.left_out)
    }

    /// Forgets what is in a schema, until somebody asks for it again. `is_own` for one that is usually loaded.
    pub fn leave_out(&mut self, name: &str, is_own: bool) {
        if let Some(index) = self.schemas.iter().position(|schema| schema.name == name) {
            let list = if is_own { &mut self.hidden } else { &mut self.left_out };
            let place = list.partition_point(|other| other.as_str() < name);
            list.insert(place, self.schemas.remove(index).name);
        }
    }

    /// Finds a table by name. Without a schema, the default schema wins.
    pub fn table(&self, schema: Option<&str>, name: &str) -> Option<(&Schema, &Table)> {
        let find = |s: &'_ &Schema| s.tables.iter().any(|t| t.name.eq_ignore_ascii_case(name));
        let schema = match schema {
            Some(schema) => self.schema(schema),
            None => self
                .default_schema
                .as_deref()
                .and_then(|d| self.schema(d))
                .filter(|s| find(s))
                .or_else(|| self.schemas.iter().find(find)),
        }?;
        named(&schema.tables, |table| &table.name, name).map(|table| (schema, table))
    }

    /// Adds the tables with a foreign key to one of these, and those with one to them.
    pub fn with_referring<'a>(&'a self, mut tables: Vec<(&'a Schema, &'a Table)>) -> Vec<(&'a Schema, &'a Table)> {
        let is_same = |a: (&Schema, &Table), b: (&Schema, &Table)| a.0.name == b.0.name && a.1.name == b.1.name;
        let mut next = 0;
        while let Some((schema, table)) = tables.get(next).copied() {
            next += 1;
            for other in self.schemas.iter().flat_map(|schema| schema.tables.iter().map(move |table| (schema, table))) {
                let refers = |key: &ForeignKey| key.target_schema == schema.name && key.target_table == table.name;
                if other.1.foreign_keys.iter().any(refers) && !tables.iter().any(|known| is_same(*known, other)) {
                    tables.push(other);
                }
            }
        }
        tables
    }

    /// Puts in the foreign keys that only the user knows, instead of the ones before.
    ///
    /// One stays out while a table or column of it is missing, or if the database has the same one by now. So those
    /// who read them need not check that.
    pub fn set_virtual_keys(&mut self, keys: &VirtualKeys) {
        let has = |table: &Table, columns: &[String]| {
            table.is_brief || columns.iter().all(|name| table.columns.iter().any(|column| column.name == *name))
        };
        let has_target = |key: &ForeignKey| {
            let schema = self.schemas.iter().find(|schema| schema.name == key.target_schema);
            let table = schema.and_then(|schema| schema.tables.iter().find(|table| table.name == key.target_table));
            table.is_some_and(|table| has(table, &key.target_columns))
        };
        let of_table = |schema: &Schema, table: &Table| -> Vec<ForeignKey> {
            let known = keys.get(&schema.name).and_then(|tables| tables.get(&table.name));
            let fits = |key: &&ForeignKey| {
                has(table, &key.columns) && has_target(key) && !table.foreign_keys.iter().any(|own| own.is_like(key))
            };
            known.into_iter().flatten().filter(fits).cloned().collect()
        };
        let tables = self.schemas.iter().flat_map(|schema| schema.tables.iter().map(move |table| (schema, table)));
        let found: Vec<_> = tables.map(|(schema, table)| of_table(schema, table)).collect();
        for (table, keys) in self.schemas.iter_mut().flat_map(|schema| &mut schema.tables).zip(found) {
            table.virtual_keys = keys;
        }
    }
}

/// Names can differ only in the case of their letters, as in `Orders` and `orders`. The one that is written like
/// this comes first.
fn named<'a, T>(all: &'a [T], name_of: impl Fn(&T) -> &String, name: &str) -> Option<&'a T> {
    let exact = all.iter().find(|one| name_of(one) == name);
    exact.or_else(|| all.iter().find(|one| name_of(one).eq_ignore_ascii_case(name)))
}

/// The introspection queries of one engine.
///
/// Every engine returns the same columns in the same order, so a single
/// [`Assembler`] builds the catalog for all of them.
pub(crate) struct CatalogQueries {
    /// `name, is_loaded, is_own`
    pub schemas: String,
    /// `name`
    pub default_schema: String,
    /// `schema, table, kind, comment`
    pub tables: String,
    /// `schema, table, name, type, not_null, primary_key, generated, default, comment,
    /// identity, attributes, default_name, default_is_named`
    pub columns: String,
    /// `schema, table, index, unique, column, constraint, partial`
    pub indexes: String,
    /// `schema, table, name, column, target_schema, target_table, target_column`
    pub foreign_keys: String,
    /// `schema, name, arguments, is_procedure`
    pub routines: Option<String>,
    /// `name, is_of_server`
    pub databases: Option<String>,
}

/// Which schemas are loaded.
pub(crate) struct Scope<'a> {
    pub engine: Engine,
    /// Narrows MySQL down to one schema.
    pub database: &'a str,
    pub wanted: &'a Wanted,
}

impl Scope<'_> {
    /// The condition for those that are usually loaded, in a query that calls their name `name`. For SQL Server, the
    /// schema has to be `s` there.
    pub(crate) fn own(&self, name: &str) -> String {
        match self.engine {
            Engine::Mysql if self.database.is_empty() => {
                format!("{name} NOT IN ('mysql', 'information_schema', 'performance_schema', 'sys')")
            }
            Engine::Mysql => format!("{name} = {}", self.literal(self.database)),
            Engine::SqlServer => "(s.schema_id = 1 OR s.schema_id BETWEEN 5 AND 16383)".into(),
            // It has one more schema of its own.
            Engine::Cockroach => format!("{name} !~ '^pg_' AND {name} NOT IN ('information_schema', 'crdb_internal')"),
            // `~` wants the whole text there.
            Engine::DuckDb => format!("{name} NOT IN ('information_schema', 'pg_catalog')"),
            Engine::ClickHouse if self.database.is_empty() => {
                format!("{name} NOT IN ('system', 'INFORMATION_SCHEMA', 'information_schema')")
            }
            Engine::ClickHouse => format!("{name} = {}", self.literal(self.database)),
            Engine::Oracle => oracle::own(name),
            _ => format!("{name} !~ '^pg_' AND {name} <> 'information_schema'"),
        }
    }

    pub fn is_loaded(&self, name: &str) -> String {
        self.visible(&self.own(name), name)
    }

    /// The condition for all that are loaded, from the one for those that usually are.
    pub fn visible(&self, own: &str, name: &str) -> String {
        let Wanted { more, hidden, shown, used, only, .. } = self.wanted;
        let list =
            |names: &BTreeSet<String>| names.iter().map(|name| self.literal(name)).collect::<Vec<_>>().join(", ");
        if let Some(only) = only {
            return format!("{name} IN ({})", list(only));
        }
        let mut visible = match shown.condition(self.engine, name) {
            Some(shown) if used.is_empty() => format!("({own} AND {shown})"),
            Some(shown) => format!("({own} AND ({shown} OR {name} IN ({})))", list(used)),
            None => own.to_owned(),
        };
        if !more.is_empty() {
            visible = format!("({visible} OR {name} IN ({}))", list(more));
        }
        if !hidden.is_empty() {
            visible += &format!(" AND {name} NOT IN ({})", list(hidden));
        }
        visible
    }

    fn literal(&self, text: &str) -> String {
        crate::edit::literal(self.engine, &Value::Text(text.to_owned()))
    }

    /// Adds that only the wanted tables count. `table` is what the query calls their name.
    pub fn of_tables(&self, visible: &str, table: &str) -> String {
        match &self.wanted.tables {
            Some(names) => {
                let names: Vec<_> = names.iter().map(|name| self.literal(name)).collect();
                format!("{visible} AND {table} IN ({})", names.join(", "))
            }
            None => visible.to_owned(),
        }
    }

    /// Lists the schemas, first those that are always loaded.
    pub fn schemas(&self, own: &str, name: &str, from: &str) -> String {
        format!(
            "SELECT {name}, CASE WHEN {visible} THEN 1 ELSE 0 END, CASE WHEN {own} THEN 1 ELSE 0 END FROM {from}
             ORDER BY CASE WHEN {own} THEN 0 WHEN {visible} THEN 1 ELSE 2 END, 1",
            visible = self.visible(own, name)
        )
    }
}

impl CatalogQueries {
    /// `schemas` is only needed for SQLite, where every attached database has its
    /// own system table.
    pub fn new(scope: &Scope<'_>, schemas: &[String]) -> Self {
        match scope.engine {
            Engine::Postgres | Engine::Cockroach => postgres(scope),
            Engine::Redshift => redshift::catalog(scope),
            Engine::Mysql => mysql(scope),
            Engine::Sqlite => sqlite(schemas),
            Engine::DuckDb => duckdb(scope),
            Engine::ClickHouse => clickhouse::catalog(scope),
            Engine::SqlServer => mssql(scope),
            Engine::Oracle => oracle::catalog(scope),
            Engine::Redis | Engine::DynamoDb | Engine::MongoDb => unreachable!("their drivers read the catalog"),
        }
    }
}

pub(crate) type Row = Vec<Value>;

#[derive(Default)]
pub(crate) struct Assembler {
    schemas: Vec<Schema>,
    left_out: Vec<String>,
    hidden: Vec<String>,
    /// `(schema, table)` to its position, so that assembling stays linear.
    tables: BTreeMap<(String, String), (usize, usize)>,
}

impl Assembler {
    pub fn schemas(&mut self, rows: &[Row]) {
        for row in rows {
            let name = text(row, 0);
            match (flag(row, 1), flag(row, 2)) {
                (true, _) => self.schemas.push(Schema { name, ..Schema::default() }),
                (false, true) => self.hidden.push(name),
                (false, false) => self.left_out.push(name),
            }
        }
    }

    pub fn tables(&mut self, rows: &[Row]) {
        for row in rows {
            let Some(schema) = self.schemas.iter().position(|s| s.name == text(row, 0)) else { continue };
            let tables = &mut self.schemas[schema].tables;
            let Entry::Vacant(place) = self.tables.entry((text(row, 0), text(row, 1))) else { continue };
            place.insert((schema, tables.len()));
            let kind = match text(row, 2).as_str() {
                "view" => TableKind::View,
                "matview" => TableKind::MaterializedView,
                "foreign" => TableKind::ForeignTable,
                _ => TableKind::Table,
            };
            tables.push(Table {
                comment: optional(row, 3),
                sorted_by: optional(row, 4),
                ..Table::new(&text(row, 1), kind)
            });
        }
    }

    pub fn columns(&mut self, rows: &[Row]) {
        for row in rows {
            let Some(table) = self.table(row) else { continue };
            table.columns.push(ColumnInfo {
                name: text(row, 2),
                type_name: text(row, 3),
                not_null: flag(row, 4),
                primary_key: flag(row, 5),
                generated: flag(row, 6),
                default: optional(row, 7),
                comment: optional(row, 8),
                identity: flag(row, 9),
                attributes: optional(row, 10),
                check: None,
                default_name: optional(row, 11),
                default_is_named: flag(row, 12),
            });
        }
    }

    /// `schema, table, column, condition`
    pub fn checks(&mut self, rows: &[Row]) {
        for row in rows {
            let column = self.table(row).and_then(|table| table.columns.iter_mut().find(|c| c.name == text(row, 2)));
            if let Some(column) = column {
                column.check = optional(row, 3);
            }
        }
    }

    /// `schema, table, column, rule`
    pub fn masks(&mut self, rows: &[Row]) {
        for row in rows {
            let column = self.table(row).and_then(|table| table.columns.iter_mut().find(|c| c.name == text(row, 2)));
            if let Some(column) = column {
                let collation = column.attributes.take().map(|sql| sql + " ").unwrap_or_default();
                column.attributes = Some(collation + &text(row, 3));
            }
        }
    }

    /// How many tables each schema has.
    pub fn counts(&self) -> BTreeMap<String, usize> {
        self.schemas.iter().map(|schema| (schema.name.clone(), schema.tables.len())).collect()
    }

    /// Marks the tables of all other schemas as brief.
    pub fn brief_outside(&mut self, full: &BTreeSet<String>) {
        for schema in self.schemas.iter_mut().filter(|schema| !full.contains(&schema.name)) {
            schema.tables.iter_mut().for_each(|table| table.is_brief = true);
        }
    }

    pub fn all_tables(&mut self) -> impl Iterator<Item = (&str, &mut Table)> {
        self.schemas
            .iter_mut()
            .flat_map(|Schema { name, tables, .. }| tables.iter_mut().map(|table| (name.as_str(), table)))
    }

    /// Adds the columns of tables that have none yet.
    pub fn more_columns(&mut self, rows: &[Row]) {
        let is_empty = |row: &&Row| {
            let place = self.tables.get(&(text(row, 0), text(row, 1)));
            place.is_some_and(|&(schema, table)| self.schemas[schema].tables[table].columns.is_empty())
        };
        let rows: Vec<Row> = rows.iter().filter(is_empty).cloned().collect();
        self.columns(&rows);
    }

    pub fn indexes(&mut self, rows: &[Row]) {
        for row in rows {
            let Some(table) = self.table(row) else { continue };
            let name = text(row, 2);
            // The rows of one index follow each other, one per column.
            if table.indexes.last().is_none_or(|i| i.name != name) {
                let (unique, constraint) = (flag(row, 3), flag(row, 5));
                table.indexes.push(Index { name, unique, constraint, ..Index::default() });
            }
            let index = table.indexes.last_mut().expect("just pushed");
            index.partial |= flag(row, 6);
            index.columns.push(optional(row, 4).unwrap_or_else(|| "<expression>".into()));
        }
    }

    pub fn foreign_keys(&mut self, rows: &[Row]) {
        for row in rows {
            let Some(table) = self.table(row) else { continue };
            let name = text(row, 2);
            if table.foreign_keys.last().is_none_or(|k| k.name != name) {
                table.foreign_keys.push(ForeignKey {
                    name,
                    target_schema: text(row, 4),
                    target_table: text(row, 5),
                    ..ForeignKey::default()
                });
            }
            let key = table.foreign_keys.last_mut().expect("just pushed");
            key.columns.push(text(row, 3));
            key.target_columns.extend(optional(row, 6));
        }
    }

    /// SQLite keeps what a foreign key refers to in the letter case of its text. Everyone who looks for the table
    /// needs the name that it has.
    pub fn spell_targets(&mut self) {
        let places = self.tables.iter().map(|((schema, table), place)| ((schema, table.to_ascii_lowercase()), *place));
        let places: HashMap<_, _> = places.collect();
        for (schema, table) in self.tables.values().copied() {
            let mut keys = mem::take(&mut self.schemas[schema].tables[table].foreign_keys);
            for key in &mut keys {
                let place = places.get(&(&key.target_schema, key.target_table.to_ascii_lowercase()));
                let Some(&(schema, table)) = place else { continue };
                let target = &self.schemas[schema].tables[table];
                key.target_table.clone_from(&target.name);
                for name in &mut key.target_columns {
                    if let Some(column) = target.columns.iter().find(|column| column.name.eq_ignore_ascii_case(name)) {
                        name.clone_from(&column.name);
                    }
                }
            }
            self.schemas[schema].tables[table].foreign_keys = keys;
        }
    }

    pub fn routines(&mut self, rows: &[Row]) {
        for row in rows {
            if let Some(schema) = self.schemas.iter_mut().find(|s| s.name == text(row, 0)) {
                let kind = if flag(row, 3) { RoutineKind::Procedure } else { RoutineKind::Function };
                let (name, arguments) = (text(row, 1), text(row, 2));
                schema.routines.push(Routine { name, arguments, kind, is_table: flag(row, 4) });
            }
        }
    }

    pub fn others(&mut self, rows: &[Row]) {
        for row in rows {
            if let Some(schema) = self.schemas.iter_mut().find(|s| s.name == text(row, 0)) {
                schema.others.extend(others::read(row));
            }
        }
    }

    pub fn finish(self, default_schema: Option<String>, databases: &[Row]) -> Result<Catalog> {
        let Self { mut schemas, left_out, hidden, .. } = self;
        for schema in &mut schemas {
            others::sort(&mut schema.others);
        }
        if schemas.is_empty() && left_out.is_empty() && hidden.is_empty() {
            return Err(DbError::new(ErrorKind::Query, "No schemas are visible to this user"));
        }
        let of_server = databases.iter().filter(|row| flag(row, 1)).map(|row| text(row, 0));
        Ok(Catalog {
            schemas,
            left_out,
            hidden,
            default_schema,
            databases: databases.iter().map(|row| text(row, 0)).collect(),
            server_databases: of_server.collect(),
            ..Catalog::default()
        })
    }

    fn table(&mut self, row: &Row) -> Option<&mut Table> {
        let &(schema, table) = self.tables.get(&(text(row, 0), text(row, 1)))?;
        Some(&mut self.schemas[schema].tables[table])
    }
}

pub(crate) fn text(row: &Row, index: usize) -> String {
    optional(row, index).unwrap_or_default()
}

pub(crate) fn optional(row: &Row, index: usize) -> Option<String> {
    row.get(index).and_then(Value::display).filter(|text| !text.is_empty())
}

pub(crate) fn flag(row: &Row, index: usize) -> bool {
    text(row, index) == "1"
}

/// Whether a schema belongs to the server itself, so that the user cannot improve anything in it.
pub(crate) fn is_of_server(engine: Engine, schema: &str) -> bool {
    match engine {
        Engine::Mysql => matches!(schema, "information_schema" | "mysql" | "performance_schema" | "sys"),
        Engine::SqlServer => matches!(schema, "INFORMATION_SCHEMA" | "sys"),
        Engine::ClickHouse => matches!(schema, "INFORMATION_SCHEMA" | "information_schema" | "system"),
        Engine::Oracle => oracle::is_of_server(schema),
        engine if engine.is_postgres_like() => {
            schema.starts_with("pg_") || matches!(schema, "crdb_internal" | "information_schema")
        }
        _ => false,
    }
}

/// Without the schemas that each session has for its own tables.
pub(crate) const POSTGRES_SCHEMAS: &str =
    "pg_namespace n WHERE n.nspname !~ '^pg_(toast|temp)' AND has_schema_privilege(n.oid, 'USAGE')";

fn postgres(scope: &Scope<'_>) -> CatalogQueries {
    // CockroachDB adds a column to a table without a primary key, and to some indexes.
    let shown = if scope.engine == Engine::Cockroach { " AND a.attishidden IS NOT TRUE" } else { "" };
    let in_schema = scope.is_loaded("n.nspname");
    let visible = scope.of_tables(&in_schema, "c.relname");
    CatalogQueries {
        schemas: scope.schemas(&scope.own("n.nspname"), "n.nspname", POSTGRES_SCHEMAS),
        default_schema: "SELECT current_schema()".into(),
        tables: format!(
            "SELECT n.nspname, c.relname,
                    CASE c.relkind WHEN 'v' THEN 'view' WHEN 'm' THEN 'matview' WHEN 'f' THEN 'foreign' ELSE 'table' END,
                    obj_description(c.oid, 'pg_class')
             FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f') AND {visible}
             ORDER BY 1, 2"
        ),
        columns: if scope.engine == Engine::Cockroach { cockroach_columns(&visible) } else { postgres_columns(&visible) },
        indexes: format!(
            "SELECT n.nspname, c.relname, ic.relname, i.indisunique::int, a.attname,
                    EXISTS (SELECT 1 FROM pg_constraint p
                            WHERE p.conindid = i.indexrelid AND p.contype IN ('p', 'u', 'x'))::int,
                    (i.indpred IS NOT NULL)::int
             FROM pg_index i
             JOIN pg_class c ON c.oid = i.indrelid
             JOIN pg_class ic ON ic.oid = i.indexrelid
             JOIN pg_namespace n ON n.oid = c.relnamespace
             CROSS JOIN LATERAL unnest(i.indkey) WITH ORDINALITY k (attnum, position)
             LEFT JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum = k.attnum AND k.attnum > 0
             WHERE {visible}{shown} AND k.position <= {KEY_COLUMNS}
             ORDER BY 1, 2, 3, k.position"
        ),
        foreign_keys: format!(
            "SELECT n.nspname, c.relname, f.conname, a.attname, tn.nspname, tc.relname, ta.attname
             FROM pg_constraint f
             JOIN pg_class c ON c.oid = f.conrelid
             JOIN pg_namespace n ON n.oid = c.relnamespace
             JOIN pg_class tc ON tc.oid = f.confrelid
             JOIN pg_namespace tn ON tn.oid = tc.relnamespace
             CROSS JOIN LATERAL unnest(f.conkey, f.confkey) WITH ORDINALITY k (source, target, position)
             JOIN pg_attribute a ON a.attrelid = f.conrelid AND a.attnum = k.source
             JOIN pg_attribute ta ON ta.attrelid = f.confrelid AND ta.attnum = k.target
             WHERE f.contype = 'f' AND {visible}
             ORDER BY 1, 2, 3, k.position"
        ),
        // Routines of extensions would bury the user's own: PostGIS alone adds hundreds.
        routines: Some(format!(
            "SELECT n.nspname, p.proname, pg_get_function_identity_arguments(p.oid), (p.prokind = 'p')::int
             FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
             WHERE {in_schema} AND NOT EXISTS (
                 SELECT 1 FROM pg_depend d
                 WHERE d.classid = 'pg_proc'::regclass AND d.objid = p.oid AND d.deptype = 'e')
             ORDER BY 1, 2, 3"
        )),
        databases: Some(
            "SELECT datname FROM pg_database
             WHERE datname = current_database()
                OR datallowconn AND NOT datistemplate AND has_database_privilege(datname, 'CONNECT')
             ORDER BY datname <> current_database(), datname"
                .into(),
        ),
    }
}

/// How many columns the key of an index `i` has. Those of `INCLUDE` come behind them, which servers before version 11 do
/// not have.
const KEY_COLUMNS: &str = "COALESCE((to_jsonb(i) ->> 'indnkeyatts')::int, i.indnatts)";

/// This runs for every column. A join in the subquery for the collation would read all
/// schemas each time, which takes seconds where every customer has a schema.
fn postgres_columns(visible: &str) -> String {
    format!(
        "SELECT n.nspname, c.relname, a.attname, format_type(a.atttypid, a.atttypmod),
                a.attnotnull::int,
                EXISTS (SELECT 1 FROM pg_index i
                        WHERE i.indrelid = c.oid AND i.indisprimary AND a.attnum = ANY (i.indkey)
                            AND a.attnum = ANY ((i.indkey::int2[])[0:{KEY_COLUMNS} - 1]))::int,
                (to_jsonb(a) ->> 'attgenerated' <> '')::int,
                pg_get_expr(d.adbin, d.adrelid), col_description(c.oid, a.attnum),
                (to_jsonb(a) ->> 'attidentity' <> '')::int,
                (SELECT format('COLLATE %s.%I', l.collnamespace::regnamespace, l.collname)
                 FROM pg_collation l WHERE l.oid = a.attcollation AND a.attcollation <> t.typcollation)
         FROM pg_attribute a
         JOIN pg_type t ON t.oid = a.atttypid
         JOIN pg_class c ON c.oid = a.attrelid
         JOIN pg_namespace n ON n.oid = c.relnamespace
         LEFT JOIN pg_attrdef d ON d.adrelid = c.oid AND d.adnum = a.attnum
         WHERE a.attnum > 0 AND NOT a.attisdropped AND c.relkind IN ('r', 'p', 'v', 'm', 'f') AND {visible}
         ORDER BY c.oid, a.attnum"
    )
}

/// CockroachDB computes these tables for each query. Without the hints it does so for every column, which
/// takes half a minute for a thousand of them, and half a second with the hints.
fn cockroach_columns(visible: &str) -> String {
    format!(
        "SELECT n.nspname, c.relname, a.attname,
                CASE WHEN a.atttypid = 'text'::regtype AND a.atttypmod > 4 THEN 'string(' || a.atttypmod - 4 || ')'
                    ELSE format_type(a.atttypid, a.atttypmod) END,
                a.attnotnull::int, (k.indrelid IS NOT NULL)::int, (a.attgenerated <> '')::int,
                CASE a.attidentity WHEN '' THEN pg_get_expr(d.adbin, d.adrelid) END, o.description,
                (a.attidentity <> '')::int, 'COLLATE ' || quote_ident(l.collname)
         FROM pg_attribute a
         INNER HASH JOIN pg_type t ON t.oid = a.atttypid
         INNER HASH JOIN pg_class c ON c.oid = a.attrelid
         INNER HASH JOIN pg_namespace n ON n.oid = c.relnamespace
         LEFT HASH JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum
         LEFT HASH JOIN (SELECT indrelid, unnest(indkey) AS attnum FROM pg_index WHERE indisprimary) k
             ON k.indrelid = a.attrelid AND k.attnum = a.attnum
         LEFT HASH JOIN pg_description o ON o.objoid = a.attrelid AND o.objsubid = a.attnum
         LEFT HASH JOIN pg_collation l ON l.oid = a.attcollation AND a.attcollation <> t.typcollation
         WHERE a.attnum > 0 AND NOT a.attisdropped AND a.attishidden IS NOT TRUE
           AND c.relkind IN ('r', 'p', 'v', 'm', 'f') AND {visible}
         ORDER BY c.oid, a.attnum"
    )
}

/// MySQL keeps plain values without quotes. Expressions have no parentheses, which they
/// need, and a backslash before each quote and backslash. MariaDB keeps SQL.
const MYSQL_DEFAULT: &str = r"CASE
    WHEN COLUMN_DEFAULT IS NULL THEN NULL
    WHEN VERSION() LIKE '%MariaDB%' THEN NULLIF(COLUMN_DEFAULT, 'NULL')
    WHEN COLUMN_DEFAULT LIKE 'CURRENT_TIMESTAMP%' AND DATETIME_PRECISION IS NOT NULL THEN COLUMN_DEFAULT
    WHEN EXTRA LIKE '%DEFAULT_GENERATED%' THEN CONCAT('(', REPLACE(REPLACE(REPLACE(
        COLUMN_DEFAULT, '\\\\', CHAR(1)), '\\''', ''''), CHAR(1), '\\'), ')')
    WHEN NUMERIC_PRECISION IS NOT NULL OR COLUMN_DEFAULT LIKE '0x%' AND DATA_TYPE LIKE '%binary' THEN COLUMN_DEFAULT
    ELSE QUOTE(COLUMN_DEFAULT) END";

/// Joined to the columns, this would double the time for them. Servers before 10.5 do not have the level.
pub(crate) const MARIADB_CHECKS: &str = "SELECT CONSTRAINT_SCHEMA, TABLE_NAME, CONSTRAINT_NAME, CHECK_CLAUSE
    FROM information_schema.CHECK_CONSTRAINTS WHERE LEVEL = 'Column'";

fn mysql(scope: &Scope<'_>) -> CatalogQueries {
    let in_schema = scope.of_tables(&scope.is_loaded("TABLE_SCHEMA"), "TABLE_NAME");
    CatalogQueries {
        schemas: scope.schemas(&scope.own("SCHEMA_NAME"), "SCHEMA_NAME", "information_schema.SCHEMATA"),
        default_schema: "SELECT DATABASE()".into(),
        tables: format!(
            "SELECT TABLE_SCHEMA, TABLE_NAME, IF(TABLE_TYPE LIKE '%VIEW', 'view', 'table'),
                    IF(TABLE_TYPE LIKE '%VIEW', '', TABLE_COMMENT)
             FROM information_schema.TABLES WHERE TABLE_TYPE <> 'SEQUENCE' AND {in_schema} ORDER BY 1, 2"
        ),
        columns: format!(
            "SELECT TABLE_SCHEMA, TABLE_NAME, COLUMN_NAME, COLUMN_TYPE, IF(IS_NULLABLE = 'NO', 1, 0),
                    IF(COLUMN_KEY = 'PRI', 1, 0),
                    IF(EXTRA LIKE '%VIRTUAL GENERATED%' OR EXTRA LIKE '%STORED GENERATED%', 1, 0),
                    {MYSQL_DEFAULT}, COLUMN_COMMENT, IF(EXTRA LIKE '%auto_increment%', 1, 0),
                    CONCAT_WS(' ', /*!80003 CONCAT('SRID ', SRS_ID), */
                        IF(COLLATION_NAME <> TABLE_COLLATION, CONCAT('COLLATE ', COLLATION_NAME), NULL),
                        IF(EXTRA LIKE '%on update %', CONCAT('ON UPDATE ',
                           SUBSTRING_INDEX(SUBSTRING(EXTRA, LOCATE('on update ', EXTRA) + 10), ' ', 1)), NULL),
                        IF(EXTRA LIKE '%INVISIBLE%', 'INVISIBLE', NULL))
             FROM information_schema.COLUMNS JOIN information_schema.TABLES USING (TABLE_SCHEMA, TABLE_NAME)
             WHERE {in_schema}
             ORDER BY TABLE_SCHEMA, TABLE_NAME, ORDINAL_POSITION"
        ),
        indexes: format!(
            "SELECT TABLE_SCHEMA, TABLE_NAME, INDEX_NAME, IF(NON_UNIQUE, 0, 1), COLUMN_NAME,
                    IF(INDEX_NAME = 'PRIMARY', 1, 0), IF(SUB_PART IS NULL, 0, 1)
             FROM information_schema.STATISTICS WHERE {in_schema}
             ORDER BY TABLE_SCHEMA, TABLE_NAME, INDEX_NAME, SEQ_IN_INDEX"
        ),
        foreign_keys: format!(
            "SELECT TABLE_SCHEMA, TABLE_NAME, CONSTRAINT_NAME, COLUMN_NAME,
                    REFERENCED_TABLE_SCHEMA, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME
             FROM information_schema.KEY_COLUMN_USAGE
             WHERE REFERENCED_TABLE_NAME IS NOT NULL AND {in_schema}
             ORDER BY TABLE_SCHEMA, TABLE_NAME, CONSTRAINT_NAME, ORDINAL_POSITION"
        ),
        routines: Some(format!(
            // In a subquery for each routine, MariaDB would read the parameters of all of them each time. Without the
            // hint, MySQL cuts a list after 1024 letters.
            "SELECT /*+ SET_VAR(group_concat_max_len = 1048576) */
                    r.ROUTINE_SCHEMA, r.ROUTINE_NAME, p.list, IF(r.ROUTINE_TYPE = 'PROCEDURE', 1, 0)
             FROM information_schema.ROUTINES r
             LEFT JOIN (SELECT SPECIFIC_SCHEMA, SPECIFIC_NAME, ROUTINE_TYPE,
                               GROUP_CONCAT(IF(PARAMETER_MODE = 'IN', '', CONCAT(PARAMETER_MODE, ' ')),
                                            PARAMETER_NAME, ' ', DTD_IDENTIFIER
                                            ORDER BY ORDINAL_POSITION SEPARATOR ', ') AS list
                        FROM information_schema.PARAMETERS WHERE ORDINAL_POSITION > 0 AND {}
                        GROUP BY SPECIFIC_SCHEMA, SPECIFIC_NAME, ROUTINE_TYPE) p
                 ON p.SPECIFIC_SCHEMA = r.ROUTINE_SCHEMA AND p.SPECIFIC_NAME = r.SPECIFIC_NAME
                    AND p.ROUTINE_TYPE = r.ROUTINE_TYPE
             WHERE r.ROUTINE_TYPE IN ('FUNCTION', 'PROCEDURE') AND {} ORDER BY 1, 2",
            scope.is_loaded("SPECIFIC_SCHEMA"),
            scope.is_loaded("r.ROUTINE_SCHEMA")
        )),
        databases: None,
    }
}

/// The name of the type `t` of the column `c`, with its length.
pub(crate) const MSSQL_TYPE: &str = "CASE
    WHEN t.is_user_defined = 1 THEN QUOTENAME(SCHEMA_NAME(t.schema_id)) + '.' + QUOTENAME(t.name)
    WHEN t.name = 'timestamp' THEN 'rowversion'
    WHEN t.name IN ('varchar', 'char', 'varbinary', 'binary', 'nvarchar', 'nchar') THEN t.name + '('
        + CASE WHEN c.max_length = -1 THEN 'max'
               ELSE CAST(c.max_length / CASE WHEN t.name LIKE 'n%' THEN 2 ELSE 1 END AS varchar(5)) END + ')'
    WHEN t.name IN ('decimal', 'numeric') THEN t.name + '(' + CAST(c.precision AS varchar(5)) + ','
        + CAST(c.scale AS varchar(5)) + ')'
    WHEN t.name IN ('datetime2', 'datetimeoffset', 'time') THEN t.name + '(' + CAST(c.scale AS varchar(5)) + ')'
    ELSE t.name END";

/// SQL Server puts each default into parentheses, and a number into two of them.
pub(crate) fn mssql_plain(definition: &str) -> String {
    let inside = |count: usize| format!("SUBSTRING({definition}, {}, LEN({definition}) - {})", count + 1, count * 2);
    format!(
        "CASE WHEN {definition} LIKE '((%))' AND {two} NOT LIKE '%[()]%' THEN {two}
              WHEN {definition} LIKE '(%)' THEN {one} ELSE {definition} END",
        one = inside(1),
        two = inside(2)
    )
}

fn mssql(scope: &Scope<'_>) -> CatalogQueries {
    // The views of the server also have what it brings along itself, which are thousands of objects.
    let Wanted { more, only, .. } = scope.wanted;
    let has_shipped = !more.is_empty() || only.iter().flatten().any(|name| is_of_server(scope.engine, name));
    let all = if has_shipped { "all_" } else { "" };
    let visible = match has_shipped {
        true => scope.visible(&format!("(o.is_ms_shipped = 0 AND {})", scope.own("s.name")), "s.name"),
        false => format!("o.is_ms_shipped = 0 AND {}", scope.is_loaded("s.name")),
    };
    let visible = scope.of_tables(&visible, "o.name");
    let comment = |minor: &str| {
        format!(
            "(SELECT TOP 1 CAST(e.value AS nvarchar(3750)) FROM sys.extended_properties e
              WHERE e.class = 1 AND e.major_id = o.object_id AND e.minor_id = {minor} AND e.name = 'MS_Description')"
        )
    };
    CatalogQueries {
        // The fixed roles have schemas too, and nobody uses those.
        schemas: scope.schemas(&scope.own("s.name"), "s.name", "sys.schemas s WHERE s.schema_id < 16384"),
        default_schema: "SELECT SCHEMA_NAME()".into(),
        tables: format!(
            "SELECT s.name, o.name, CASE WHEN o.type = 'V' THEN 'view' ELSE 'table' END, {}
             FROM sys.{all}objects o JOIN sys.schemas s ON s.schema_id = o.schema_id
             WHERE o.type IN ('U', 'V') AND {visible} ORDER BY 1, 2",
            comment("0")
        ),
        columns: format!(
            "SELECT s.name, o.name, c.name, {MSSQL_TYPE}, CASE WHEN c.is_nullable = 1 THEN 0 ELSE 1 END,
                    CASE WHEN EXISTS (
                        SELECT 1 FROM sys.index_columns x JOIN sys.indexes i
                            ON i.object_id = x.object_id AND i.index_id = x.index_id AND i.is_primary_key = 1
                        WHERE x.object_id = c.object_id AND x.column_id = c.column_id) THEN 1 ELSE 0 END,
                    CASE WHEN c.is_computed = 1 OR t.name = 'timestamp'
                              OR COLUMNPROPERTY(c.object_id, c.name, 'GeneratedAlwaysType') > 0 THEN 1 ELSE 0 END,
                    CASE WHEN c.is_computed = 1 THEN k.definition ELSE {default} END, {comment},
                    CASE WHEN c.is_identity = 1 THEN 1 ELSE 0 END,
                    CASE WHEN c.collation_name <> CAST(DATABASEPROPERTYEX(DB_NAME(), 'Collation') AS sysname)
                         THEN 'COLLATE ' + c.collation_name END,
                    d.name, CASE WHEN d.is_system_named = 0 THEN 1 ELSE 0 END
             FROM sys.{all}columns c
             JOIN sys.{all}objects o ON o.object_id = c.object_id
             JOIN sys.schemas s ON s.schema_id = o.schema_id
             JOIN sys.types t ON t.user_type_id = c.user_type_id
             LEFT JOIN sys.default_constraints d ON d.object_id = c.default_object_id
             LEFT JOIN sys.computed_columns k ON k.object_id = c.object_id AND k.column_id = c.column_id
             WHERE o.type IN ('U', 'V') AND {visible} ORDER BY 1, 2, c.column_id",
            default = mssql_plain("d.definition"),
            comment = comment("c.column_id")
        ),
        // The columns of a columnstore all count as included.
        indexes: format!(
            "SELECT s.name, o.name, i.name, CASE WHEN i.is_unique = 1 THEN 1 ELSE 0 END, c.name,
                    CASE WHEN i.is_primary_key = 1 OR i.is_unique_constraint = 1 THEN 1 ELSE 0 END,
                    CASE WHEN i.has_filter = 1 THEN 1 ELSE 0 END
             FROM sys.indexes i
             JOIN sys.objects o ON o.object_id = i.object_id
             JOIN sys.schemas s ON s.schema_id = o.schema_id
             JOIN sys.index_columns x ON x.object_id = i.object_id AND x.index_id = i.index_id
                  AND (x.is_included_column = 0 OR i.type IN (5, 6))
             JOIN sys.columns c ON c.object_id = x.object_id AND c.column_id = x.column_id
             WHERE i.name IS NOT NULL AND i.is_hypothetical = 0 AND o.type IN ('U', 'V') AND {visible}
             ORDER BY 1, 2, 3, x.key_ordinal, x.index_column_id"
        ),
        foreign_keys: format!(
            "SELECT s.name, o.name, f.name, c.name, OBJECT_SCHEMA_NAME(f.referenced_object_id),
                    OBJECT_NAME(f.referenced_object_id), r.name
             FROM sys.foreign_keys f
             JOIN sys.objects o ON o.object_id = f.parent_object_id
             JOIN sys.schemas s ON s.schema_id = o.schema_id
             JOIN sys.foreign_key_columns x ON x.constraint_object_id = f.object_id
             JOIN sys.columns c ON c.object_id = x.parent_object_id AND c.column_id = x.parent_column_id
             JOIN sys.columns r ON r.object_id = x.referenced_object_id AND r.column_id = x.referenced_column_id
             WHERE {visible} ORDER BY 1, 2, 3, x.constraint_column_id"
        ),
        routines: Some(format!(
            "SELECT s.name, o.name,
                    STUFF((SELECT ', ' + c.name + ' ' + {MSSQL_TYPE} + CASE WHEN c.is_output = 1 THEN ' OUT' ELSE '' END
                           FROM sys.{all}parameters c JOIN sys.types t ON t.user_type_id = c.user_type_id
                           WHERE c.object_id = o.object_id AND c.parameter_id > 0 ORDER BY c.parameter_id
                           FOR XML PATH(''), TYPE).value('.', 'nvarchar(max)'), 1, 2, ''),
                    CASE WHEN o.type IN ('P', 'PC') THEN 1 ELSE 0 END,
                    CASE WHEN o.type IN ('IF', 'TF', 'FT') THEN 1 ELSE 0 END
             FROM sys.{all}objects o JOIN sys.schemas s ON s.schema_id = o.schema_id
             WHERE o.type IN ('P', 'PC', 'FN', 'IF', 'TF', 'FS', 'FT') AND {visible} ORDER BY 1, 2"
        )),
        databases: Some(
            "SELECT name, CASE WHEN database_id > 4 OR database_id = DB_ID() THEN 0 ELSE 1 END
             FROM sys.databases WHERE database_id = DB_ID() OR state = 0 AND HAS_DBACCESS(name) = 1
             ORDER BY CASE WHEN database_id = DB_ID() THEN 0 ELSE 1 END, 2, name"
                .into(),
        ),
    }
}

/// The columns of one table or view, like [`CatalogQueries::columns`].
pub(crate) fn sqlite_columns(schema: &str, table: &str) -> String {
    let [schema, table] = [schema, table].map(|name| crate::edit::literal(Engine::Sqlite, &Value::Text(name.into())));
    format!(
        "SELECT {schema}, {table}, name, type, \"notnull\", pk > 0, hidden > 1, dflt_value, NULL, 0, NULL, NULL, cid
         FROM pragma_table_xinfo({table}, {schema}) WHERE hidden <> 1 ORDER BY cid"
    )
}

fn duckdb(scope: &Scope<'_>) -> CatalogQueries {
    // The schemas that come with DuckDB are in a database of their own, with views that count as temporary.
    let is_here = |schema: &str, database: &str| {
        format!("({database} = current_database() OR {database} = 'system' AND {schema} <> 'main')")
    };
    let of_tables = |alias: &str| {
        let schema = format!("{alias}.schema_name");
        let is_loaded =
            format!("{} AND {}", is_here(&schema, &format!("{alias}.database_name")), scope.is_loaded(&schema));
        (scope.of_tables(&is_loaded, &format!("{alias}.table_name")), is_loaded)
    };
    let (of_table, is_loaded) = of_tables("t");
    let view = of_table.replace("t.table_name", "t.view_name");
    let same_table = "t.database_oid = k.database_oid AND t.schema_oid = k.schema_oid AND t.table_oid = k.table_oid";
    CatalogQueries {
        schemas: scope.schemas(
            &scope.own("s.schema_name"),
            "s.schema_name",
            &format!("(SELECT * FROM duckdb_schemas() o WHERE {}) s", is_here("o.schema_name", "o.database_name")),
        ),
        default_schema: "SELECT current_schema()".into(),
        tables: format!(
            "SELECT t.schema_name, t.table_name, 'table', t.comment FROM duckdb_tables() t
             WHERE NOT t.temporary AND {of_table}
             UNION ALL
             SELECT t.schema_name, t.view_name, 'view', t.comment FROM duckdb_views() t
             WHERE (t.internal OR NOT t.temporary) AND {view}
             ORDER BY 1, 2"
        ),
        // It has an expression for what it computes, which is no default.
        columns: format!(
            "SELECT t.schema_name, t.table_name, t.column_name, t.data_type, (NOT t.is_nullable)::INT,
                    EXISTS (SELECT 1 FROM duckdb_constraints() k WHERE k.constraint_type = 'PRIMARY KEY' AND {same_table}
                            AND list_contains(k.constraint_column_names, t.column_name))::INT,
                    t.is_generated::INT, CASE WHEN NOT t.is_generated THEN t.column_default END, t.comment, 0,
                    NULL, NULL, NULL
             FROM duckdb_columns() t WHERE {of_table} ORDER BY t.schema_name, t.table_name, t.column_index"
        ),
        // An index only has the SQL of its columns, where a name can have quotes.
        indexes: format!(
            "SELECT t.schema_name, t.table_name, t.constraint_name, 1, t.column, 1, 0, t.place
             FROM (SELECT *, unnest(constraint_column_names) AS column,
                          generate_subscripts(constraint_column_names, 1) AS place FROM duckdb_constraints()) t
             WHERE t.constraint_type IN ('PRIMARY KEY', 'UNIQUE') AND {of_table}
             UNION ALL
             SELECT t.schema_name, t.table_name, t.index_name, t.is_unique::INT, k.column_name, 0, 0, t.place
             FROM (SELECT *, unnest(expressions::VARCHAR[]) AS part,
                          generate_subscripts(expressions::VARCHAR[], 1) AS place FROM duckdb_indexes()) t
             LEFT JOIN duckdb_columns() k
                    ON {same_table} AND t.part IN (k.column_name, '\"' || replace(k.column_name, '\"', '\"\"') || '\"')
             WHERE {of_table}
             ORDER BY 1, 2, 3, 8"
        ),
        foreign_keys: format!(
            "SELECT t.schema_name, t.table_name, t.constraint_name, t.column, t.schema_name, t.referenced_table, t.target
             FROM (SELECT *, unnest(constraint_column_names) AS column, unnest(referenced_column_names) AS target,
                          generate_subscripts(constraint_column_names, 1) AS place FROM duckdb_constraints()) t
             WHERE t.constraint_type = 'FOREIGN KEY' AND {of_table} ORDER BY 1, 2, t.constraint_index, t.place"
        ),
        // Variants of a macro can only go together.
        routines: Some(format!(
            "SELECT t.schema_name, t.function_name,
                    array_to_string(list_transform(list_zip(any_value(t.parameters), any_value(t.parameter_types)),
                                                   lambda x: concat_ws(' ', x[1], x[2])), ', '),
                    0, (t.function_type = 'table_macro')::INT
             FROM duckdb_functions() t
             WHERE t.function_type IN ('macro', 'table_macro') AND NOT t.internal AND {is_loaded}
             GROUP BY t.schema_name, t.function_name, t.function_type, t.function_oid ORDER BY 1, 2"
        )),
        databases: None,
    }
}

fn sqlite(schemas: &[String]) -> CatalogQueries {
    // Each attached database has its own sqlite_master, so one query per schema
    // is glued together.
    let per_schema = |template: &str, order: &str| {
        let parts: Vec<String> = schemas
            .iter()
            .map(|schema| {
                template
                    .replace("{s}", &crate::edit::literal(Engine::Sqlite, &Value::Text(schema.clone())))
                    .replace("{master}", &crate::edit::qualified(Engine::Sqlite, schema, "sqlite_master"))
            })
            .collect();
        format!("SELECT * FROM ({}) ORDER BY {order}", parts.join(" UNION ALL "))
    };
    const TABLES: &str = "m.type IN ('table', 'view') AND m.name NOT LIKE 'sqlite\\_%' ESCAPE '\\'";
    CatalogQueries {
        schemas: "SELECT name, 1, 1 FROM pragma_database_list WHERE name <> 'temp' ORDER BY seq".into(),
        default_schema: "SELECT 'main'".into(),
        tables: per_schema(&format!("SELECT {{s}}, m.name, m.type, NULL FROM {{master}} m WHERE {TABLES}"), "1, 2"),
        // `hidden` is 2 or 3 for generated columns and 1 for columns of virtual tables.
        columns: per_schema(
            &format!(
                "SELECT {{s}}, m.name, c.name, c.type, c.\"notnull\", c.pk > 0, c.hidden > 1, c.dflt_value, NULL, 0, NULL, NULL, c.cid
                 FROM {{master}} m JOIN pragma_table_xinfo(m.name, {{s}}) c WHERE c.hidden <> 1 AND {TABLES}"
            ),
            "1, 2, 13",
        ),
        indexes: per_schema(
            &format!(
                "SELECT {{s}}, m.name, i.name, i.\"unique\", c.name, i.origin <> 'c', i.partial, c.seqno
                 FROM {{master}} m JOIN pragma_index_list(m.name, {{s}}) i JOIN pragma_index_info(i.name, {{s}}) c WHERE {TABLES}"
            ),
            "1, 2, 3, 8",
        ),
        foreign_keys: per_schema(
            &format!(
                "SELECT {{s}}, m.name, m.name || '_fk_' || f.id, f.\"from\", {{s}}, f.\"table\", f.\"to\", f.seq
                 FROM {{master}} m JOIN pragma_foreign_key_list(m.name, {{s}}) f WHERE {TABLES}"
            ),
            "1, 2, 3, 8",
        ),
        routines: None,
        databases: None,
    }
}
