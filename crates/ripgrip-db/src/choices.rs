//! What can stand in a column: true or false, the labels of an enum, or the rows that a foreign key can lead to.

use std::collections::HashMap;

use ripgrip_sql::{TokenKind, tokenize};

use crate::{
    Column, ColumnInfo, Engine, Result, Session, Table, Value, ValueKind,
    catalog::text,
    copy::Family,
    data_search::DataSearch,
    edit::{EditTarget, first_rows, literal, qualified, quote},
    generate::{is_text, words_of},
};

/// People search in more than this.
const MOST: usize = 200;

/// Columns that tell people which row it is, the best ones first.
const NAMES: [&str; 11] =
    ["name", "title", "label", "subject", "username", "login", "email", "mail", "code", "slug", "sku"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices {
    pub rows: Vec<Choice>,
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// What to type into the cell. A foreign key over several columns has one for each of them.
    pub values: Vec<String>,
    /// What the values stand for, such as the name of a customer.
    pub note: String,
}

impl Choice {
    fn new(value: impl Into<String>, note: &str) -> Self {
        Self { values: vec![value.into()], note: note.to_owned() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChoicesFrom {
    /// The type already tells them.
    Type(Vec<Choice>),
    /// The server knows the labels of the enum.
    Labels { schema: String, table: String, column: String },
    /// The rows of the table that a foreign key refers to.
    Rows {
        schema: String,
        /// Only has the columns to read: those of the key, and after them the one with a name for the row.
        table: Table,
        keys: usize,
    },
}

impl ChoicesFrom {
    pub fn of_type(target: &EditTarget, shown: &Column, info: &ColumnInfo) -> Option<Self> {
        let EditTarget { engine, schema, table } = target.clone();
        let names_labels = match engine {
            Engine::ClickHouse => shown.kind == ValueKind::Enum,
            Engine::Mysql | Engine::DuckDb => info.type_name.to_ascii_lowercase().starts_with("enum("),
            _ => false,
        };
        if shown.kind == ValueKind::Enum && !names_labels {
            return Some(Self::Labels { schema, table, column: info.name.clone() });
        }
        if names_labels {
            let labels = labels_in(engine, &info.type_name).into_iter();
            return Some(Self::Type(labels.map(|label| Choice::new(label, "")).collect()));
        }
        if shown.kind == ValueKind::Bool {
            return Some(Self::Type(["true", "false"].map(|value| Choice::new(value, "")).to_vec()));
        }
        // MySQL and SQLite have numbers for them.
        let is_flag = Family::of(engine, &info.type_name) == Family::Bool;
        is_flag.then(|| Self::Type(vec![Choice::new("1", "true"), Choice::new("0", "false")]))
    }

    /// The rows of a table, by the columns that a foreign key refers to.
    pub(crate) fn rows(engine: Engine, schema: &str, table: &Table, keys: &[String]) -> Option<Self> {
        let find = |name: &String| table.columns.iter().find(|column| column.name.eq_ignore_ascii_case(name));
        let mut columns = keys.iter().map(find).collect::<Option<Vec<_>>>()?;
        columns.extend(name_of(engine, table, &columns));
        let columns = columns.into_iter().cloned().collect();
        let (indexes, foreign_keys, virtual_keys) = (Vec::new(), Vec::new(), Vec::new());
        let table = Table { columns, indexes, foreign_keys, virtual_keys, ..table.clone() };
        Some(Self::Rows { schema: schema.to_owned(), table, keys: keys.len() })
    }
}

/// The column that reads like a name for the rows.
fn name_of<'a>(engine: Engine, table: &'a Table, keys: &[&ColumnInfo]) -> Option<&'a ColumnInfo> {
    let rank = |column: &ColumnInfo| {
        let words = words_of(&column.name);
        let called = NAMES.iter().position(|name| words.last().is_some_and(|word| word == name));
        let is_unique = |name: &String| {
            table.indexes.iter().any(|index| index.unique && !index.partial && index.columns == [name.as_str()])
        };
        // As in `city.city`.
        let is_like_table = column.name.eq_ignore_ascii_case(&table.name);
        called.or_else(|| (is_like_table || is_unique(&column.name)).then_some(NAMES.len()))
    };
    let texts = table.columns.iter().filter(|column| is_text(engine, &column.type_name) && !keys.contains(column));
    texts.filter_map(|column| Some((rank(column)?, column))).min_by_key(|(rank, _)| *rank).map(|(_, column)| column)
}

impl Session {
    /// The first choices. `search` only picks out rows of another table: those that have all of its words in their key
    /// or their name.
    pub async fn choices(&mut self, from: &ChoicesFrom, search: &str) -> Result<Choices> {
        let (schema, table, keys) = match from {
            ChoicesFrom::Type(rows) => return Ok(Choices { rows: rows.clone(), has_more: false }),
            ChoicesFrom::Labels { schema, table, column } => {
                let labels = self.labels(schema, table).await?.remove(column).unwrap_or_default();
                let rows = labels.into_iter().map(|label| Choice::new(label, "")).collect();
                return Ok(Choices { rows, has_more: false });
            }
            ChoicesFrom::Rows { schema, table, keys } => (schema, table, *keys),
        };
        let engine = self.engine();
        let columns: Vec<_> = table.columns.iter().map(|column| quote(engine, &column.name)).collect();
        let has = |word: &str| DataSearch { text: word.to_owned(), ..DataSearch::default() }.condition(engine, table);
        let Some(found) = search.split_whitespace().map(has).collect::<Option<Vec<_>>>() else {
            return Ok(Choices::default());
        };
        let known = columns[..keys].iter().map(|key| format!("{key} IS NOT NULL"));
        let conditions: Vec<_> = known.chain(found.into_iter().map(|found| format!("({found})"))).collect();
        let from = format!(
            "{} WHERE {} ORDER BY {}",
            qualified(engine, schema, &table.name),
            conditions.join(" AND "),
            columns[..keys].join(", ")
        );
        let rows = self.rows(&first(engine, &columns.join(", "), &from, MOST + 1)).await?;
        let has_more = rows.len() > MOST;
        let choice = |row: Vec<Value>| {
            let mut values: Vec<_> = row.iter().map(|value| value.display().unwrap_or_default()).collect();
            let note = values.split_off(keys).pop().unwrap_or_default();
            Choice { values, note }
        };
        Ok(Choices { rows: rows.into_iter().take(MOST).map(choice).collect(), has_more })
    }

    /// The labels of the enums in a table of PostgreSQL or CockroachDB, by the names of their columns.
    pub(crate) async fn labels(&mut self, schema: &str, table: &str) -> Result<HashMap<String, Vec<String>>> {
        let engine = self.engine();
        let name = literal(engine, &Value::Text(qualified(engine, schema, table)));
        // A domain can have an enum below it.
        let sql = format!(
            "SELECT a.attname, e.enumlabel FROM pg_attribute a JOIN pg_type t ON t.oid = a.atttypid
             JOIN pg_enum e ON e.enumtypid IN (t.oid, t.typbasetype)
             WHERE a.attrelid = {name}::regclass ORDER BY a.attnum, e.enumsortorder"
        );
        let mut labels: HashMap<String, Vec<String>> = HashMap::new();
        for row in self.rows(&sql).await? {
            labels.entry(text(&row, 0)).or_default().push(text(&row, 1));
        }
        Ok(labels)
    }
}

/// The labels in a type such as `enum('small','large')`.
pub(crate) fn labels_in(engine: Engine, type_name: &str) -> Vec<String> {
    let tokens = tokenize(type_name, engine.dialect()).into_iter().filter(|token| token.kind == TokenKind::String);
    let texts = tokens.map(|token| type_name[token.range()].trim_matches('\''));
    match engine {
        Engine::ClickHouse => texts.map(|text| text.replace("\\'", "'").replace("\\\\", "\\")).collect(),
        _ => texts.map(|text| text.replace("''", "'")).collect(),
    }
}

/// The first rows of a query.
pub(crate) fn first(engine: Engine, columns: &str, from: &str, most: usize) -> String {
    match engine {
        Engine::SqlServer => format!("SELECT TOP ({most}) {columns} FROM {from}"),
        _ => format!("SELECT {columns} FROM {from} {}", first_rows(engine, most)),
    }
}
