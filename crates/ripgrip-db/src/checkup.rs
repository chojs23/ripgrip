//! Looks for tables and indexes that make a database slower than it has to be.
//!
//! The structure says which keys and indexes there are. What only the server knows, such as how
//! often it has used an index, comes from [`Session::checkup`](crate::Session::checkup).

use std::collections::{HashMap, HashSet};

use crate::{
    Catalog, Column, DbObject, Engine, ForeignKey, ObjectKind, Result, ResultSet, Table, TableKind, Value, ValueKind,
    catalog::is_of_server,
    change::{Item, PartKind},
    complete::identifier,
    design::index_sql,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    /// To delete or change a row, the database looks for those that refer to it. Without an index
    /// it reads the whole table each time. Joins do so as well.
    ForeignKeys,
    UnusedIndexes,
    DuplicateIndexes,
    PrimaryKeys,
}

#[derive(Debug, Default)]
pub struct Checkup {
    pub lists: Vec<CheckList>,
    /// The day since which the server counts how often it uses an index, if it tells.
    pub since: Option<String>,
}

#[derive(Debug)]
pub struct CheckList {
    pub check: Check,
    /// Not every server counts the use of its indexes, and not every user may see it.
    pub findings: Result<Vec<Finding>>,
}

/// A table, or a foreign key or an index of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Finding {
    pub schema: String,
    pub table: String,
    /// Empty if it is about the table.
    pub name: String,
    pub columns: Vec<String>,
    /// The table that a key refers to, or the index that makes another one needless.
    pub other: String,
    /// How many the table has, roughly.
    pub rows: Option<u64>,
    pub bytes: Option<u64>,
}

/// The schema, the table and the index.
pub(crate) type IndexName = (String, String, String);

/// What the server says about an index. The structure of a database leaves out most of it.
#[derive(Debug, Default)]
pub(crate) struct IndexFacts {
    pub name: IndexName,
    /// The columns in their order. `None` for an expression, or for the start of a text.
    pub columns: Vec<Option<String>>,
    /// All that makes a column of an index different from others: the kind of the index, the
    /// direction, the collation and so on.
    pub signature: Vec<String>,
    pub unique: bool,
    /// It cannot go away on its own, as it belongs to a constraint, to a bigger index, or is the
    /// table itself.
    pub fixed: bool,
    /// Only some rows are in it.
    pub partial: bool,
    /// Finds the rows with a value of its columns, as the check of a foreign key needs it.
    pub finds_rows: bool,
    /// It holds more columns, which are only there to be read.
    pub includes: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Facts {
    pub indexes: Vec<IndexFacts>,
    /// How often each one was used. An index that is not in here was not counted.
    pub uses: Option<Result<HashMap<IndexName, u64>>>,
    pub bytes: HashMap<IndexName, u64>,
    pub rows: HashMap<(String, String), u64>,
    /// What is wrong with these is wrong with the whole table, and is changed there.
    pub partitions: HashSet<(String, String)>,
    pub since: Option<String>,
}

impl Check {
    /// In English, as the names of all lists.
    pub fn name(self) -> &'static str {
        match self {
            Self::ForeignKeys => "Missing Indexes",
            Self::UnusedIndexes => "Unused Indexes",
            Self::DuplicateIndexes => "Duplicates",
            Self::PrimaryKeys => "No Primary Key",
        }
    }

    pub fn is_about_indexes(self) -> bool {
        matches!(self, Self::UnusedIndexes | Self::DuplicateIndexes)
    }

    pub fn table(self, findings: &[Finding]) -> ResultSet {
        let columns: &[(&str, ValueKind)] = match self {
            Self::ForeignKeys => &[
                ("schema", ValueKind::Text),
                ("table", ValueKind::Text),
                ("foreign key", ValueKind::Text),
                ("columns", ValueKind::Text),
                ("refers to", ValueKind::Text),
                ("rows", ValueKind::Number),
            ],
            Self::UnusedIndexes => &[
                ("schema", ValueKind::Text),
                ("table", ValueKind::Text),
                ("index", ValueKind::Text),
                ("columns", ValueKind::Text),
                ("rows", ValueKind::Number),
                ("bytes", ValueKind::Number),
            ],
            Self::DuplicateIndexes => &[
                ("schema", ValueKind::Text),
                ("table", ValueKind::Text),
                ("index", ValueKind::Text),
                ("columns", ValueKind::Text),
                ("covered by", ValueKind::Text),
                ("bytes", ValueKind::Number),
            ],
            Self::PrimaryKeys => {
                &[("schema", ValueKind::Text), ("table", ValueKind::Text), ("rows", ValueKind::Number)]
            }
        };
        // Not every server tells these.
        let is_known = |&&(name, _): &&(&str, ValueKind)| match name {
            "rows" => findings.iter().any(|finding| finding.rows.is_some()),
            "bytes" => findings.iter().any(|finding| finding.bytes.is_some()),
            _ => true,
        };
        let columns: Vec<_> = columns.iter().filter(is_known).collect();
        let row = |finding: &Finding| {
            let number = |number: Option<u64>| number.map_or(Value::Null, |number| Value::Number(number.to_string()));
            let cell = |&&(name, _): &&(&str, ValueKind)| match name {
                "schema" => Value::Text(finding.schema.clone()),
                "table" => Value::Text(finding.table.clone()),
                "columns" => Value::Text(finding.columns.join(", ")),
                "refers to" | "covered by" => Value::Text(finding.other.clone()),
                "rows" => number(finding.rows),
                "bytes" => number(finding.bytes),
                _ => Value::Text(finding.name.clone()),
            };
            columns.iter().map(cell).collect()
        };
        let column = |&&(name, kind): &&(&str, ValueKind)| Column {
            name: name.to_owned(),
            type_name: String::new(),
            kind,
            origin: None,
        };
        ResultSet {
            columns: columns.iter().map(column).collect(),
            rows: findings.iter().map(row).collect(),
            ..ResultSet::default()
        }
    }
}

impl Finding {
    /// The index itself, to drop it.
    pub fn index(&self) -> Item {
        let kind = ObjectKind::Table(TableKind::Table);
        let table = DbObject { schema: self.schema.clone(), name: self.table.clone(), kind };
        Item::Part { table, name: self.name.clone(), kind: PartKind::Index }
    }

    fn of(table: &(String, String), facts: &Facts) -> Self {
        let (schema, name) = table.clone();
        Self { schema, table: name, rows: facts.rows.get(table).copied(), ..Self::default() }
    }

    fn of_index(index: &IndexFacts, facts: &Facts) -> Self {
        let (schema, table, name) = index.name.clone();
        let columns = index.columns.iter().zip(&index.signature);
        // What has no name is told as it is in the index.
        let columns = columns.map(|(column, signature)| column.as_ref().unwrap_or(signature).clone()).collect();
        let bytes = facts.bytes.get(&index.name).copied();
        Self { name, columns, bytes, ..Self::of(&(schema, table), facts) }
    }
}

/// The statements for the indexes that these foreign keys need. PostgreSQL can make one while others go on
/// writing into the table, which takes longer and cannot be a part of a transaction.
pub fn create_indexes(
    engine: Engine,
    catalog: Option<&Catalog>,
    findings: &[Finding],
    concurrently: bool,
) -> Vec<String> {
    /// The longest name that PostgreSQL takes. Others take one more, or many more.
    const MAX_NAME: usize = 63;
    let kind = if concurrently { "INDEX CONCURRENTLY" } else { "INDEX" };
    // In some engines, tables and all their indexes share their names.
    let place = |schema: &str, name: &str| (schema.to_owned(), name.to_lowercase());
    let schemas = catalog.into_iter().flat_map(|catalog| &catalog.schemas);
    let tables = schemas.flat_map(|schema| schema.tables.iter().map(move |table| (&schema.name, table)));
    let mut taken: HashSet<_> = tables
        .flat_map(|(schema, table)| {
            let indexes = table.indexes.iter().map(|index| &index.name);
            indexes.chain([&table.name]).map(move |name| place(schema, name))
        })
        .collect();
    let (mut statements, mut done) = (Vec::new(), HashSet::new());
    for Finding { schema, table, columns, .. } in findings {
        // Two keys can have the same columns.
        if !done.insert((schema, table, columns)) {
            continue;
        }
        let mut count = 0;
        let name = loop {
            let end = if count == 0 { "_idx".to_owned() } else { format!("_idx{count}") };
            let mut name = format!("{table}_{}", columns.join("_"));
            while name.len() + end.len() > MAX_NAME {
                name.pop();
            }
            name += &end;
            if taken.insert(place(schema, &name)) {
                break name;
            }
            count += 1;
        };
        let columns: Vec<_> = columns.iter().map(|column| identifier(engine, column)).collect();
        statements.push(index_sql(engine, kind, &name, schema, table, "", &columns));
    }
    statements
}

pub(crate) fn check(engine: Engine, catalog: &Catalog, facts: Facts) -> Checkup {
    let schemas = catalog.schemas.iter().filter(|schema| !is_of_server(engine, &schema.name));
    let tables = schemas.flat_map(|schema| {
        let tables = schema.tables.iter().filter(|table| table.kind == TableKind::Table);
        tables.map(|table| ((schema.name.clone(), table.name.clone()), table))
    });
    let mut indexes: HashMap<(String, String), Vec<&IndexFacts>> = HashMap::new();
    for index in &facts.indexes {
        let (schema, table, _) = index.name.clone();
        indexes.entry((schema, table)).or_default().push(index);
    }

    let (mut keys, mut unused, mut duplicates, mut without_key) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let uses = facts.uses.as_ref().and_then(|uses| uses.as_ref().ok());
    for (name, table) in tables {
        let own = indexes.get(&name).map_or(&[][..], Vec::as_slice);
        if !facts.partitions.contains(&name) {
            let has_index = |key: &&ForeignKey| is_primary(table, key) || own.iter().any(|index| serves(index, key));
            keys.extend(table.foreign_keys.iter().filter(|key| !has_index(key)).map(|key| Finding {
                name: key.name.clone(),
                columns: key.columns.clone(),
                other: key.target_table.clone(),
                ..Finding::of(&name, &facts)
            }));
            if !table.columns.is_empty() && !table.columns.iter().any(|column| column.primary_key) {
                without_key.push(Finding::of(&name, &facts));
            }
        }
        for index in own.iter().filter(|index| !index.fixed) {
            if let Some(other) = own.iter().find(|other| makes_needless(other, index)) {
                duplicates.push(Finding { other: other.name.2.clone(), ..Finding::of_index(index, &facts) });
            }
            // One that is unique keeps rows out, even if no query needs it.
            let is_unused = |index: &IndexFacts| {
                !index.fixed && !index.unique && uses.is_some_and(|uses| uses.get(&index.name) == Some(&0))
            };
            // Each foreign key keeps one, or the next check would find it.
            let is_needed = |key: &ForeignKey| {
                let mut others = own.iter().filter(|other| other.name != index.name && serves(other, key));
                serves(index, key) && others.all(|other| is_unused(other) && index.name < other.name)
            };
            if is_unused(index) && !table.foreign_keys.iter().any(is_needed) {
                unused.push(Finding::of_index(index, &facts));
            }
        }
    }

    // The biggest ones matter most.
    keys.sort_by_key(|finding| std::cmp::Reverse(finding.rows));
    unused.sort_by_key(|finding| std::cmp::Reverse(finding.bytes));
    duplicates.sort_by_key(|finding| std::cmp::Reverse(finding.bytes));
    without_key.sort_by_key(|finding| std::cmp::Reverse(finding.rows));
    let mut lists = vec![CheckList { check: Check::ForeignKeys, findings: Ok(keys) }];
    if let Some(uses) = facts.uses {
        lists.push(CheckList { check: Check::UnusedIndexes, findings: uses.map(|_| unused) });
    }
    lists.push(CheckList { check: Check::DuplicateIndexes, findings: Ok(duplicates) });
    lists.push(CheckList { check: Check::PrimaryKeys, findings: Ok(without_key) });
    Checkup { lists, since: facts.since }
}

/// SQLite has no index for a primary key that is the number of the row.
fn is_primary(table: &Table, key: &ForeignKey) -> bool {
    let mut primary = table.columns.iter().filter(|column| column.primary_key);
    match (primary.next(), primary.next(), &key.columns[..]) {
        (Some(only), None, [column]) => only.name.eq_ignore_ascii_case(column),
        _ => false,
    }
}

/// The order of the columns does not matter for a key, but all of them have to come first in the index.
fn serves(index: &IndexFacts, key: &ForeignKey) -> bool {
    // CockroachDB spreads the entries with a column that it fills in by itself.
    let is_own = |column: &&Option<String>| {
        column.as_ref().is_some_and(|name| name.starts_with("crdb_internal_") && name.contains("_shard_"))
    };
    let first: Vec<_> = index.columns.iter().skip_while(is_own).take(key.columns.len()).flatten().collect();
    let has = |column: &String| first.iter().any(|other| other.eq_ignore_ascii_case(column));
    index.finds_rows && first.len() == key.columns.len() && key.columns.iter().all(has)
}

/// Whether nothing is lost without `index`, as all that it can do, `other` does too.
fn makes_needless(other: &IndexFacts, index: &IndexFacts) -> bool {
    if other.name == index.name || index.partial || other.partial || index.includes {
        return false;
    }
    let same = other.signature == index.signature;
    if index.unique && !(same && other.unique) {
        return false;
    }
    if !same {
        // An index of these kinds is only of use for all of its columns together. The last is of SQL Server.
        let is_whole = |kind: &String| ["FULLTEXT ", "HASH ", "7 "].iter().any(|whole| kind.starts_with(whole));
        return other.signature.starts_with(&index.signature) && !index.signature.first().is_some_and(is_whole);
    }
    // Of two that are the same, one has to stay.
    let can_go =
        |one: &IndexFacts, instead: &IndexFacts| !one.fixed && !one.includes && (!one.unique || instead.unique);
    !can_go(other, index) || other.name < index.name
}
