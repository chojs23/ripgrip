//! Finds out what fits into a table.

use std::collections::{HashMap, HashSet};

use super::{Facts, MOST_ROWS, Model, Pool, is_text, read_day, rules::rules, scale_of, scaled};
use crate::{
    Catalog, ColumnInfo, DbError, DbObject, Engine, ErrorKind, ForeignKey, ObjectKind, Result, Session, Table,
    TableKind, Value,
    catalog::text,
    copy::Family,
    edit::{literal, qualified, quote},
};
use ripgrip_sql::{TokenKind, tokenize};

/// So many rows show what the values of a table look like.
const SAMPLE: usize = 1000;
/// New rows refer to at most so many different ones.
const MOST_TARGETS: usize = 10_000;
/// A column with more different values than these has no list of them.
const MOST_VALUES: usize = 20;
/// Fewer rows do not tell whether values come up again and again.
const ROWS_FOR_LIST: usize = 30;
/// Longer texts are no values to choose from.
const MOST_LETTERS: usize = 40;

impl Session {
    /// Finds out what fits into a table, from its structure, its first rows and the tables that it refers to.
    pub async fn learn(&mut self, schema: &str, table: &str) -> Result<Model> {
        let engine = self.engine();
        let catalog = self.introspect().await?;
        let own = find(&catalog, schema, table);
        let (schema, table) = own.ok_or_else(|| DbError::query(format!("The table {table} does not exist")))?;
        let name = qualified(engine, schema, &table.name);

        let sample = self.sample(engine, &name, table).await?;
        let mut facts: Vec<_> = table.columns.iter().map(|info| Facts::new(engine, info)).collect();
        for (column, values) in &sample {
            facts[*column].observe(engine, &table.columns[*column], values);
        }
        self.learn_rules(engine, schema, table, &mut facts).await?;

        let place = |name: &String| table.columns.iter().position(|column| column.name.eq_ignore_ascii_case(name));
        let mut keys: Vec<Vec<usize>> = Vec::new();
        let primary: Vec<_> = (0..table.columns.len()).filter(|&column| table.columns[column].primary_key).collect();
        // The server alone knows for which rows a partial index counts.
        let unique = table.indexes.iter().filter(|index| index.unique && !index.partial);
        let unique = unique.filter_map(|index| index.columns.iter().map(place).collect::<Option<Vec<_>>>());
        for mut key in std::iter::once(primary).chain(unique) {
            key.sort_unstable();
            if !key.is_empty() && !keys.contains(&key) {
                keys.push(key);
            }
        }
        for &column in keys.iter().flatten().collect::<HashSet<_>>() {
            if matches!(facts[column].family, Family::Integer(_)) {
                let largest = format!("SELECT max({}) FROM {name}", quote(engine, &table.columns[column].name));
                let largest = self.rows(&largest).await?;
                let largest = largest.first().and_then(|row| text(row, 0).parse().ok());
                facts[column].last = Some(largest.unwrap_or(0));
            }
        }

        let mut pools = Vec::new();
        for key in &table.foreign_keys {
            pools.extend(self.pool(engine, &catalog, (&name, table), key, &keys).await?);
        }
        let has_rows = sample.iter().any(|(_, values)| !values.is_empty());
        Ok(Model { engine, schema: schema.to_owned(), table: table.clone(), facts, pools, keys, has_rows })
    }

    /// The first rows, column by column. What can be large or has no simple text is left out.
    async fn sample(&mut self, engine: Engine, name: &str, table: &Table) -> Result<Vec<(usize, Vec<Value>)>> {
        let read = table.columns.iter().enumerate().filter_map(|(index, info)| {
            let column = quote(engine, &info.name);
            match Family::of(engine, &info.type_name) {
                Family::Bytes | Family::Json => None,
                Family::Text | Family::Varchar(_) | Family::Char(_) if is_text(engine, &info.type_name) => {
                    // It has no functions for a text with a collation.
                    let cast = if engine == Engine::Cockroach { "::text" } else { "" };
                    Some((index, format!("SUBSTRING({column}{cast}, 1, {})", MOST_LETTERS + 1)))
                }
                Family::Text | Family::Varchar(_) | Family::Char(_) => None,
                _ => Some((index, column)),
            }
        });
        let (mut places, mut columns): (Vec<_>, Vec<_>) = read.unzip();
        if columns.is_empty() {
            // It still tells whether there are any rows.
            (places, columns) = (vec![0], vec!["1".to_owned()]);
        }
        let columns = columns.join(", ");
        let rows = self.rows(&first(engine, &columns, name, SAMPLE)).await?;
        let mut values = vec![Vec::new(); places.len()];
        for row in rows {
            values.iter_mut().zip(row).for_each(|(values, value)| values.push(value));
        }
        Ok(places.into_iter().zip(values).collect())
    }

    /// Adds what the types and rules of the table allow.
    async fn learn_rules(&mut self, engine: Engine, schema: &str, table: &Table, facts: &mut [Facts]) -> Result<()> {
        for (info, facts) in table.columns.iter().zip(facts.iter_mut()) {
            let name = info.type_name.to_ascii_lowercase();
            if engine == Engine::Mysql && (name.starts_with("enum(") || name.starts_with("set(")) {
                facts.values = texts_in(engine, &info.type_name);
            }
        }
        let place = |name: &str| table.columns.iter().position(|column| column.name == name);
        if matches!(engine, Engine::Postgres | Engine::Cockroach) {
            let name = literal(engine, &Value::Text(qualified(engine, schema, &table.name)));
            let labels = format!(
                "SELECT a.attname, e.enumlabel FROM pg_attribute a JOIN pg_enum e ON e.enumtypid = a.atttypid
                 WHERE a.attrelid = {name}::regclass ORDER BY a.attnum, e.enumsortorder"
            );
            let mut values: HashMap<usize, Vec<String>> = HashMap::new();
            for row in self.rows(&labels).await? {
                if let Some(column) = place(&text(&row, 0)) {
                    values.entry(column).or_default().push(text(&row, 1));
                }
            }
            values.into_iter().for_each(|(column, values)| facts[column].values = values);
        }

        let object =
            DbObject { schema: schema.to_owned(), name: table.name.clone(), kind: ObjectKind::Table(TableKind::Table) };
        let ddl = match self.ddl(&object).await {
            Ok(ddl) => ddl,
            // Without the right to see the rules, they show when a row breaks one.
            Err(error) if error.kind == ErrorKind::Query => return Ok(()),
            Err(error) => return Err(error),
        };
        // MariaDB and SQL Server keep JSON as a text, and check it.
        let checks = ddl.to_ascii_lowercase();
        for (info, facts) in table.columns.iter().zip(facts.iter_mut()) {
            let name = quote(engine, &info.name).to_ascii_lowercase();
            if ["json_valid", "isjson"].iter().any(|check| checks.contains(&format!("{check}({name})"))) {
                facts.family = Family::Json;
            }
        }
        let names: Vec<_> = table.columns.iter().map(|column| column.name.as_str()).collect();
        for rule in rules(&ddl, engine.dialect(), &names) {
            let facts = &mut facts[rule.column];
            if !rule.values.is_empty() {
                facts.values = rule.values;
            }
            facts.from = rule.from.or(facts.from.take());
            facts.to = rule.to.or(facts.to.take());
        }
        Ok(())
    }

    /// The rows that a foreign key can lead to.
    async fn pool(
        &mut self,
        engine: Engine,
        catalog: &Catalog,
        (own_name, own): (&str, &Table),
        key: &ForeignKey,
        keys: &[Vec<usize>],
    ) -> Result<Option<Pool>> {
        let Some((schema, target)) = find(catalog, &key.target_schema, &key.target_table) else { return Ok(None) };
        let place = |name: &String| own.columns.iter().position(|column| column.name.eq_ignore_ascii_case(name));
        let Some(columns) = key.columns.iter().map(place).collect::<Option<Vec<_>>>() else { return Ok(None) };
        // SQLite does not say which columns `REFERENCES customers` means.
        let targets: Vec<&str> = match key.target_columns.is_empty() {
            true => target.columns.iter().filter(|c| c.primary_key).map(|c| c.name.as_str()).collect(),
            false => key.target_columns.iter().map(String::as_str).collect(),
        };
        if targets.len() != columns.len() {
            return Ok(None);
        }
        let targets: Vec<_> = targets.into_iter().map(|name| format!("t.{}", quote(engine, name))).collect();
        let mut conditions: Vec<_> = targets.iter().map(|target| format!("{target} IS NOT NULL")).collect();
        // Such as the one profile of a user. Those that have one are taken.
        let unique = keys.iter().find(|unique| unique.iter().all(|column| columns.contains(column)));
        if let Some(unique) = unique {
            let same = columns.iter().zip(&targets).filter(|(column, _)| unique.contains(column));
            let same =
                same.map(|(&column, target)| format!("o.{} = {target}", quote(engine, &own.columns[column].name)));
            let same = same.collect::<Vec<_>>().join(" AND ");
            conditions.push(format!("NOT EXISTS (SELECT 1 FROM {own_name} o WHERE {same})"));
        }
        let most = if unique.is_some() { MOST_ROWS / 10 } else { MOST_TARGETS };
        let from = format!("{} t WHERE {}", qualified(engine, schema, &target.name), conditions.join(" AND "));
        let rows = self.rows(&first(engine, &targets.join(", "), &from, most)).await?;
        Ok(Some(Pool { table: target.name.clone(), columns, rows, is_once: unique.is_some() }))
    }
}

impl Facts {
    fn new(engine: Engine, info: &ColumnInfo) -> Self {
        let family = match info.type_name.as_str() {
            "money" if engine.is_postgres_like() => Family::Decimal(Some("19,2".into())),
            "time with time zone" => Family::Time,
            name => Family::of(engine, name),
        };
        Self { family, values: Vec::new(), range: None, from: None, to: None, last: None, nulls: 0 }
    }

    /// Learns from the values of the first rows.
    fn observe(&mut self, engine: Engine, info: &ColumnInfo, values: &[Value]) {
        let texts: Vec<String> = values.iter().filter_map(Value::display).collect();
        if texts.is_empty() {
            return;
        }
        self.nulls = ((values.len() - texts.len()) * 100 / values.len()) as u8;
        let mut different: Vec<&String> = Vec::new();
        for text in &texts {
            if different.len() <= MOST_VALUES && !different.contains(&text) {
                different.push(text);
            }
        }
        let is_choice = is_text(engine, &info.type_name) || matches!(self.family, Family::Integer(_));
        let is_short = different.iter().all(|text| text.chars().count() <= MOST_LETTERS);
        let come_again = texts.len() >= ROWS_FOR_LIST && different.len() * 3 <= texts.len();
        if is_choice && is_short && come_again && different.len() <= MOST_VALUES {
            self.values = different.into_iter().cloned().collect();
            return;
        }
        let scale = scale_of(&self.family);
        let ends = |mut read: Vec<(i128, &String)>| {
            read.sort_unstable_by_key(|(number, _)| *number);
            let (first, last) = (read.first()?, read.last()?);
            (first.0 < last.0).then(|| (first.1.clone(), last.1.clone()))
        };
        self.range = match &self.family {
            family if family.is_number() => {
                ends(texts.iter().filter_map(|text| Some((scaled(text, scale)?, text))).collect())
            }
            Family::Date | Family::Timestamp | Family::Moment => {
                let days = texts.iter().filter_map(|text| Some((read_day(text)?.into(), text))).collect();
                ends(days).map(|(from, to)| (from[..10].to_owned(), to[..10].to_owned()))
            }
            _ => None,
        };
    }
}

/// PostgreSQL can have tables whose names only differ in the size of the letters.
fn find<'a>(catalog: &'a Catalog, schema: &str, table: &str) -> Option<(&'a str, &'a Table)> {
    let exact = catalog.schemas.iter().find(|own| own.name == schema);
    let exact = exact.and_then(|own| Some((own, own.tables.iter().find(|own| own.name == table)?)));
    exact.or_else(|| catalog.table(Some(schema), table)).map(|(schema, table)| (schema.name.as_str(), table))
}

fn first(engine: Engine, columns: &str, from: &str, most: usize) -> String {
    match engine {
        Engine::SqlServer => format!("SELECT TOP ({most}) {columns} FROM {from}"),
        _ => format!("SELECT {columns} FROM {from} LIMIT {most}"),
    }
}

/// The texts of a type such as `enum('small','large')`.
fn texts_in(engine: Engine, type_name: &str) -> Vec<String> {
    let tokens = tokenize(type_name, engine.dialect()).into_iter().filter(|token| token.kind == TokenKind::String);
    tokens.map(|token| type_name[token.range()].trim_matches('\'').replace("''", "'")).collect()
}
