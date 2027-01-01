use std::collections::{BTreeSet, HashMap};

use ripgrip_sql::{Dialect, tokenize, unquote};

use crate::{
    ErrorKind, Result, Session, Value,
    catalog::{Row, text},
    complete::identifier,
    oracle::{go_on_numbering, text_of},
    session::Engine,
};

/// How many values one list may have.
const MOST_NAMES: usize = 1000;

impl Session {
    /// Adds the size to the type of each vector. Only newer versions know both. `places` are those of the schema, the
    /// table, the column and the type.
    pub(crate) async fn complete_vectors(&mut self, columns: &mut [Row], places: [usize; 4]) -> Result<()> {
        let [schema, table, column, type_name] = places;
        let tables = columns.iter().filter(|row| text(row, type_name) == "VECTOR").map(|row| text(row, table));
        let tables: BTreeSet<String> = tables.collect();
        if tables.is_empty() {
            return Ok(());
        }
        let names = tables.iter().take(MOST_NAMES).map(|name| text_of(name)).collect::<Vec<_>>().join(", ");
        // Without names, it takes ten times as long.
        let of_tables = if tables.len() > MOST_NAMES { String::new() } else { format!(" AND table_name IN ({names})") };
        let sizes = format!(
            "SELECT owner, table_name, column_name, vector_info FROM all_tab_cols WHERE data_type = 'VECTOR'{of_tables}"
        );
        let sizes: HashMap<[String; 3], String> = self
            .rows(&sizes)
            .await?
            .iter()
            .map(|row| ([0, 1, 2].map(|index| text(row, index)), text(row, 3)))
            .collect();
        for row in columns.iter_mut().filter(|row| text(row, type_name) == "VECTOR") {
            if let Some(size) = sizes.get(&[schema, table, column].map(|index| text(row, index)))
                && !size.is_empty()
            {
                row[type_name] = Value::Text(size.clone());
            }
        }
        Ok(())
    }

    /// Lets the numbered columns go on behind the numbers that they got from a file or another table. Returns why not,
    /// if that fails.
    pub(in crate::session) async fn pass_identities(
        &mut self,
        table: &str,
        columns: &[&str],
    ) -> Result<Option<String>> {
        let names: Vec<String> = tokenize(table, Dialect::Oracle)
            .into_iter()
            .filter(|token| &table[token.range()] != ".")
            .map(|token| unquote(&table[token.range()]))
            .collect();
        let (schema, name) = match names.as_slice() {
            [schema, name] => (text_of(schema), text_of(name)),
            [name] => ("SYS_CONTEXT('USERENV', 'CURRENT_SCHEMA')".into(), text_of(name)),
            _ => return Ok(None),
        };
        let numbered = format!(
            "SELECT i.column_name, i.generation_type || CASE c.default_on_null WHEN 'YES' THEN ' ON NULL' END
             FROM all_tab_identity_cols i
             JOIN all_tab_cols c ON c.owner = i.owner AND c.table_name = i.table_name AND c.column_name = i.column_name
             WHERE i.owner = {schema} AND i.table_name = {name}"
        );
        let numbered = self.rows(&numbered).await?;
        let Some(row) = numbered.iter().find(|row| columns.contains(&text(row, 0).as_str())) else { return Ok(None) };
        let warning = |reason: &str| Some(format!("New rows may get numbers that are taken: {reason}"));
        if self.manual {
            return Ok(warning("changing the next number would commit the transaction"));
        }
        // This commits the rows. They are all there by now.
        match self.exec(&go_on_numbering(table, &identifier(Engine::Oracle, &text(row, 0)), &text(row, 1))).await {
            Ok(()) => Ok(None),
            Err(error) if error.kind == ErrorKind::Query => Ok(warning(&error.message)),
            Err(error) => Err(error),
        }
    }
}
