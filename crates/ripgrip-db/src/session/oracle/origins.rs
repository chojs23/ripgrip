use super::{ENGINE, Worker};
use crate::{
    Origin, Value, edit,
    session::origins::{Reading, catalog_of},
};

impl Worker {
    /// The columns of tables that a query shows. The server does not tell.
    pub(super) fn origins(&mut self, sql: &str) -> Option<Vec<Option<Origin>>> {
        let reading = Reading::new(sql, ENGINE)?;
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
        let rows = self.conn.query(&question, &[]).ok()?;
        let (mut columns, mut schema) = (Vec::new(), None);
        for row in rows {
            let row = row.ok()?;
            columns.push([row.get(0).ok()?, row.get(1).ok()?, row.get(2).ok()?]);
            schema = Some(row.get(3).ok()?);
        }
        let shown = reading.origins(&catalog_of(schema, columns))?;
        Some(shown.into_iter().map(|(_, origin)| origin).collect())
    }
}
