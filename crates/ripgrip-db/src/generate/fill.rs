//! Adds the rows.

use std::collections::HashMap;

use super::{Generation, Maker, Model};
use crate::{
    DbError, Engine, ErrorKind, Outcome, Result, Session, Value,
    catalog::text,
    edit::{literal, qualified, quote},
    import,
};

/// SQLite takes up to 500 queries in one.
const BATCH_QUERIES: usize = 200;

impl Session {
    /// Adds all rows, or none if one does not fit. `progress` gets the number of rows so far. It can stop by
    /// returning `false`.
    pub async fn generate(
        &mut self,
        generation: &Generation,
        mut progress: impl FnMut(usize) -> bool,
    ) -> Result<Outcome> {
        let model = &*generation.model;
        let name = qualified(model.engine, &model.schema, &model.table.name);
        let fill = async |session: &mut Session| {
            let mut maker = Maker::new(generation)?;
            let written = maker.written();
            let columns: Vec<&str> = written.iter().map(|&column| model.table.columns[column].name.as_str()).collect();
            let quoted: Vec<_> = columns.iter().map(|column| quote(model.engine, column)).collect();
            let head = format!("INSERT INTO {name} ({}) VALUES ", quoted.join(", "));
            session.take_numbers(&name, &columns, true).await?;
            let mut count = 0;
            let (most_rows, _) = import::batch(model.engine);
            while count < generation.rows {
                let batch = most_rows.min(generation.rows - count);
                let mut rows = (0..batch).map(|_| maker.row()).collect::<Result<Vec<_>>>()?;
                if model.has_rows {
                    session.avoid_clashes(model, &name, &mut maker, &mut rows).await?;
                }
                let rows: Vec<_> = rows.iter().map(|row| model.sql(&written, row)).collect();
                session.add_rows(&head, &rows).await?;
                count += batch;
                if !progress(count) {
                    return Err(DbError::new(ErrorKind::Cancelled, "Stopped"));
                }
            }
            let warning = session.pass_numbers(&name, &columns).await?;
            Ok(Outcome { count, warning })
        };
        self.keep_values().await?;
        self.make_and_fill(&[], &name, fill).await
    }

    /// Makes other rows in place of those whose key is in the table already.
    async fn avoid_clashes(
        &mut self,
        model: &Model,
        table: &str,
        maker: &mut Maker<'_>,
        rows: &mut [Vec<Value>],
    ) -> Result<()> {
        let mut open: Vec<usize> = (0..rows.len()).collect();
        while !open.is_empty() {
            // Another row can clash with another key, so it is looked at from the start.
            let mut changed = Vec::new();
            for (key, columns) in maker.keys().into_iter().enumerate() {
                for index in self.taken(model, table, columns, rows, &open).await? {
                    if !changed.contains(&index) {
                        rows[index] = maker.instead_of(std::mem::take(&mut rows[index]), key)?;
                        changed.push(index);
                    }
                }
            }
            open = changed;
        }
        Ok(())
    }

    /// Which of the rows have a key that is in the table.
    async fn taken(
        &mut self,
        model: &Model,
        table: &str,
        columns: &[usize],
        rows: &[Vec<Value>],
        open: &[usize],
    ) -> Result<Vec<usize>> {
        // One query for all values takes the server far less time than one for each.
        if let &[column] = columns
            && open.iter().all(|&index| rows[index][column] != Value::Null)
        {
            let plain = |value: &Value| value.display().unwrap_or_default().trim_end().to_lowercase();
            let mut places: HashMap<String, Vec<usize>> = HashMap::new();
            for &index in open {
                places.entry(plain(&rows[index][column])).or_default().push(index);
            }
            let values: Vec<_> = open.iter().map(|&index| model.value(column, &rows[index][column])).collect();
            let name = quote(model.engine, &model.table.columns[column].name);
            let found = format!("SELECT DISTINCT {name} FROM {table} WHERE {name} IN ({})", values.join(", "));
            let found = self.rows(&found).await?;
            let found: Option<Vec<_>> = found.iter().map(|row| places.get(&plain(row.first()?))).collect();
            // A server can write a value in another way than it was made, such as 1.50 for 1.5.
            if let Some(found) = found {
                return Ok(found.into_iter().flatten().copied().collect());
            }
        }
        let mut taken = Vec::new();
        for open in open.chunks(BATCH_QUERIES) {
            let query = |&index: &usize| {
                let same = columns.iter().map(|&column| model.is_same(column, &rows[index][column]));
                format!("SELECT {index} FROM {table} WHERE {}", same.collect::<Vec<_>>().join(" AND "))
            };
            let queries: Vec<_> = open.iter().map(query).collect();
            let found = self.rows(&queries.join(" UNION ALL ")).await?;
            taken.extend(found.iter().filter_map(|row| text(row, 0).parse::<usize>().ok()));
        }
        Ok(taken)
    }
}

impl Model {
    fn sql(&self, columns: &[usize], row: &[Value]) -> String {
        let values: Vec<_> = columns.iter().map(|&column| self.value(column, &row[column])).collect();
        format!("({})", values.join(", "))
    }

    fn value(&self, column: usize, value: &Value) -> String {
        match value {
            Value::Text(text) => import::value(self.engine, &self.table.columns[column], text),
            value => literal(self.engine, value),
        }
    }

    fn is_same(&self, column: usize, value: &Value) -> String {
        let name = quote(self.engine, &self.table.columns[column].name);
        match value {
            // Only there, a second row without a value is one too many.
            Value::Null if self.engine == Engine::SqlServer => format!("{name} IS NULL"),
            value => format!("{name} = {}", self.value(column, value)),
        }
    }
}
