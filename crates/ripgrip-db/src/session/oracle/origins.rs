use super::{ENGINE, Worker, if_possible};
use crate::{
    Origin, Result, Value, edit,
    session::origins::{Reading, catalog_of},
};

impl Worker {
    /// The columns of tables that a query shows. The server does not tell.
    pub(super) fn origins(&mut self, sql: &str) -> Result<Option<Vec<Option<Origin>>>> {
        let Some(reading) = Reading::new(sql, ENGINE) else { return Ok(None) };
        let literal = |name: &str| edit::literal(ENGINE, &Value::Text(name.to_owned()));
        let current = "SYS_CONTEXT('USERENV', 'CURRENT_SCHEMA')";
        let named = reading.tables.iter().map(|(schema, name)| {
            let schema = schema.as_deref().map_or_else(|| current.to_owned(), literal);
            format!("({schema}, {})", literal(name))
        });
        let question = format!(
            "SELECT owner, table_name, column_name, {current} FROM all_tab_cols
             WHERE (owner, table_name) IN ({}) AND hidden_column = 'NO'
             ORDER BY owner, table_name, internal_column_id",
            named.collect::<Vec<_>>().join(", ")
        );
        let found = self.conn.query(&question, &[]).and_then(|rows| {
            let (mut columns, mut schema) = (Vec::new(), None);
            for row in rows {
                let row = row?;
                columns.push([row.get(0)?, row.get(1)?, row.get(2)?]);
                schema = Some(row.get(3)?);
            }
            Ok((columns, schema))
        });
        let Some((columns, schema)) = if_possible(found)? else { return Ok(None) };
        let shown = reading.origins(&catalog_of(schema, columns));
        Ok(shown.map(|shown| shown.into_iter().map(|(_, origin)| origin).collect()))
    }
}
