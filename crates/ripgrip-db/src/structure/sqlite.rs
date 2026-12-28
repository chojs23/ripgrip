use super::{Kind, Object, Part, PartKind, Place, Structure, clause, take_apart};
use crate::{
    Engine, Result, Session, Value,
    catalog::text,
    edit::{literal, qualified},
};

impl Session {
    /// SQLite keeps the text of each statement, and always without the schema.
    pub(super) async fn sqlite_structure(&mut self, structure: &mut Structure) -> Result<()> {
        let engine = Engine::Sqlite;
        let schema = structure.schema.name.clone();
        let schema_text = literal(engine, &Value::Text(schema.clone()));
        // A virtual table makes its shadow tables by itself.
        let master = format!(
            "SELECT type, name, tbl_name, sql FROM {}
             WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' AND name NOT IN (
                 SELECT name FROM pragma_table_list WHERE schema = {schema_text} AND type = 'shadow')
             ORDER BY type NOT IN ('table', 'view'), name",
            qualified(engine, &schema, "sqlite_master")
        );
        for row in self.rows(&master).await? {
            let (name, table, sql) = (text(&row, 1), text(&row, 2), text(&row, 3));
            let part = match text(&row, 0).as_str() {
                "table" => {
                    structure.objects.push(Object { parts: table_parts(&sql), ..Object::new(Kind::Table, name, sql) });
                    continue;
                }
                "view" => {
                    structure.objects.push(Object::new(Kind::View, name, sql));
                    continue;
                }
                "index" => PartKind::Index,
                _ => PartKind::Trigger,
            };
            // A trigger keeps the name of its table as somebody has typed it.
            let is_table = |object: &&mut Object| object.name.eq_ignore_ascii_case(&table);
            if let Some(object) = structure.objects.iter_mut().find(is_table) {
                object.parts.push(Part::new(part, name, sql, Place::Apart));
            }
        }

        let sequence = qualified(engine, &schema, "sqlite_sequence");
        let exists =
            format!("SELECT 1 FROM {} WHERE name = 'sqlite_sequence'", qualified(engine, &schema, "sqlite_master"));
        if !self.rows(&exists).await?.is_empty() {
            for row in self.rows(&format!("SELECT name, seq FROM {sequence}")).await? {
                let (name, number) = (text(&row, 0), text(&row, 1));
                if let Some(object) = structure.objects.iter_mut().find(|object| object.name == name) {
                    let name = literal(engine, &Value::Text(name));
                    for sql in [
                        format!("DELETE FROM sqlite_sequence WHERE name = {name}"),
                        format!("INSERT INTO sqlite_sequence (name, seq) VALUES ({name}, {number})"),
                    ] {
                        object.parts.push(Part::new(PartKind::Counter, "", sql, Place::Apart));
                    }
                }
            }
        }
        Ok(())
    }
}

fn table_parts(sql: &str) -> Vec<Part> {
    let dialect = Engine::Sqlite.dialect();
    let is_virtual = sql.split_whitespace().nth(1).is_some_and(|word| word.eq_ignore_ascii_case("virtual"));
    // The arguments of a virtual table are not columns.
    let Some((clauses, options)) = take_apart(sql, dialect).filter(|_| !is_virtual) else {
        return vec![Part::new(PartKind::Options, "", sql, Place::Inside)];
    };
    let mut parts: Vec<Part> = clauses.into_iter().map(|sql| clause(sql, dialect)).collect();
    parts.push(Part::new(PartKind::Options, "", options, Place::Inside));
    parts
}
