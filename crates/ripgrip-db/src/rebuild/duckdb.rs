//! Changes of a DuckDB table that DuckDB has no statement for.
//!
//! It cannot add or drop a check or a foreign key, and hardly changes a table that has an index. So the rows wait in a
//! temporary table until the new one is there. Unlike for SQLite, the catalog knows enough to write all of it anew.

use ripgrip_sql::{Dialect, TokenKind, unquote};

use crate::{
    Check, ColumnInfo, Engine, ForeignKey, Index, Table,
    change::path,
    complete::identifier,
    design::{Design, DesignedColumn},
    structure::{Object, PartKind, on_table, words},
};

const ENGINE: Engine = Engine::DuckDb;
const DIALECT: Dialect = Dialect::DuckDb;

/// The statements that put a new table in the place of the old one, without its indexes and triggers. `copied` are the
/// new and the old names of the columns that keep their values.
pub(crate) fn replace_table(
    (old, new): (&str, &str),
    create: &str,
    before: &[ColumnInfo],
    copied: &[(&str, &str)],
) -> Vec<String> {
    const WAITING: &str = "ripgrip_old_rows";
    let names = |names: &mut dyn Iterator<Item = &str>| {
        names.map(|name| identifier(ENGINE, name)).collect::<Vec<_>>().join(", ")
    };
    let all: Vec<String> =
        before.iter().map(|info| format!("{} {}", identifier(ENGINE, &info.name), info.type_name)).collect();
    vec![
        format!("CREATE TEMP TABLE {WAITING} ({})", all.join(", ")),
        // `*` makes this fail if somebody else has added a column by now. Its values would be lost.
        format!("INSERT INTO temp.{WAITING} SELECT * FROM {old}"),
        format!("DROP TABLE {old}"),
        create.to_owned(),
        format!(
            "INSERT INTO {new} ({})\nSELECT {} FROM temp.{WAITING}",
            names(&mut copied.iter().map(|(new, _)| *new)),
            names(&mut copied.iter().map(|(_, old)| *old))
        ),
        format!("DROP TABLE temp.{WAITING}"),
    ]
}

/// Whether `ALTER TABLE … ADD COLUMN` takes the column, with any rows and indexes.
pub(crate) fn can_be_added(info: &ColumnInfo) -> bool {
    !info.not_null && !info.generated && !info.primary_key && info.attributes.is_none()
}

impl Design {
    pub(super) fn duckdb_needs_table(&self, old: &Table) -> bool {
        let before = Self::of(&self.schema, old);
        let has_index = before.indexes.iter().any(|index| !index.constraint);
        let has_key = old.columns.iter().any(|info| info.primary_key);
        // A constraint holds on to its columns. Which ones a check uses is not worth a look.
        let is_held = |info: &ColumnInfo| {
            let of_index = old.indexes.iter().any(|index| index.constraint && index.columns.contains(&info.name));
            let of_key = old.foreign_keys.iter().any(|key| key.columns.contains(&info.name));
            info.primary_key || of_index || of_key || !old.checks.is_empty()
        };
        let is_altered = |info: &ColumnInfo| {
            let kept = self.columns.iter().find(|column| column.origin.as_ref() == Some(&info.name));
            kept.is_none_or(|kept| (&kept.info.name, &kept.info.type_name) != (&info.name, &info.type_name))
        };
        let changes_value = |column: &DesignedColumn| match &column.origin {
            None => !can_be_added(&column.info),
            Some(origin) => {
                old.columns.iter().any(|info| info.name == *origin && info.not_null != column.info.not_null)
            }
        };
        let adds_constraint = self.indexes.iter().any(|index| index.constraint && !before.indexes.contains(index));
        let new_key = self.has_new_key(old);
        self.foreign_keys != before.foreign_keys
            || self.checks != before.checks
            || before.indexes.iter().any(|index| index.constraint && !self.indexes.contains(index))
            || new_key && has_key
            || self.columns.iter().any(|column| column.origin.is_none() && column.info.attributes.is_some())
            || old.columns.iter().any(|info| is_altered(info) && (has_index || is_held(info)))
            || has_index
                && (new_key || adds_constraint || self.name != old.name || self.columns.iter().any(changes_value))
    }

    /// The statements that turn `old` into this with a new table. `stored` is what DuckDB has about the old one.
    pub(super) fn duckdb_rebuild(&self, old: &Table, stored: &Object) -> Result<Vec<String>, String> {
        self.check(ENGINE)?;
        let [table, new] = [&old.name, &self.name].map(|name| path(ENGINE, &self.schema, name));
        let kept = self.columns.iter().filter(|column| !column.info.generated);
        let copied: Vec<(&str, &str)> =
            kept.filter_map(|column| Some((column.info.name.as_str(), column.origin.as_deref()?))).collect();
        let mut created = self.with_new_names(old).create(ENGINE)?.into_iter();
        let create = created.next().unwrap_or_default();
        let mut statements = replace_table((&table, &new), &create, &old.columns, &copied);
        statements.extend(created);
        // Later than the rows, which are not new to them.
        statements.extend(stored.parts(PartKind::Trigger).map(|part| on_table(&part.sql, &new)));
        Ok(statements)
    }

    /// What was there before still calls the columns by their old names, and can use some that are gone.
    fn with_new_names(&self, old: &Table) -> Self {
        let before = Self::of(&self.schema, old);
        let find = |name: &str| old.columns.iter().find(|info| info.name.eq_ignore_ascii_case(name));
        // `None` for a column that is gone, and the text itself for what is no column.
        let renamed = |name: &str| match find(name) {
            Some(info) => {
                let kept = self.columns.iter().find(|column| column.origin.as_ref() == Some(&info.name));
                kept.map(|column| column.info.name.clone())
            }
            None => Some(name.to_owned()),
        };
        let in_sql = |sql: &str| {
            let mut sql = sql.to_owned();
            let tokens = words(&sql, DIALECT);
            for (index, token) in tokens.iter().enumerate().rev() {
                let is_call = tokens.get(index + 1).is_some_and(|next| &sql[next.range()] == "(");
                let is_name = matches!(token.kind, TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Keyword);
                let name = unquote(&sql[token.range()]);
                if !is_name || is_call || find(&name).is_none() {
                    continue;
                }
                let new = renamed(&name)?;
                if !new.eq_ignore_ascii_case(&name) {
                    sql.replace_range(token.range(), &identifier(ENGINE, &new));
                }
            }
            Some(sql)
        };
        let all = |columns: &[String]| columns.iter().map(|name| renamed(name)).collect::<Option<Vec<_>>>();

        let columns = self.columns.iter().map(|column| {
            let attributes = column.info.attributes.as_ref().and_then(|sql| in_sql(sql));
            let attributes = if column.origin.is_some() { attributes } else { column.info.attributes.clone() };
            DesignedColumn { info: ColumnInfo { attributes, ..column.info.clone() }, ..column.clone() }
        });
        let indexes = self.indexes.iter().filter_map(|index| {
            if !before.indexes.contains(index) {
                return Some(index.clone());
            }
            let new = |text: &String| if find(text).is_some() { renamed(text) } else { in_sql(text) };
            Some(Index { columns: index.columns.iter().map(new).collect::<Option<_>>()?, ..index.clone() })
        });
        let checks = self.checks.iter().filter_map(|check| match before.checks.contains(check) {
            true => Some(Check { condition: in_sql(&check.condition)?, ..check.clone() }),
            false => Some(check.clone()),
        });
        let foreign_keys = self.foreign_keys.iter().filter_map(|key| {
            if !before.foreign_keys.contains(key) {
                return Some(key.clone());
            }
            let to_itself = key.target_table.eq_ignore_ascii_case(&old.name);
            let target_columns = if to_itself { all(&key.target_columns)? } else { key.target_columns.clone() };
            let target_table = if to_itself { self.name.clone() } else { key.target_table.clone() };
            Some(ForeignKey { columns: all(&key.columns)?, target_columns, target_table, ..key.clone() })
        });
        Self {
            columns: columns.collect(),
            indexes: indexes.collect(),
            checks: checks.collect(),
            foreign_keys: foreign_keys.collect(),
            ..self.clone()
        }
    }
}
