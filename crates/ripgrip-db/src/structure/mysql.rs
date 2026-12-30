use ripgrip_sql::{TokenKind, tokenize};

use super::{Kind, Object, Part, PartKind, Place, Structure, clause, take_apart, words};
use crate::{
    Engine, Result, Session, TableKind,
    catalog::{Assembler, optional, text},
    change::path,
    complete::identifier,
    edit::quote,
};

const DIALECT: ripgrip_sql::Dialect = ripgrip_sql::Dialect::Mysql;

impl Session {
    /// The catalog cuts the default of a binary column at its first zero byte. Only the text of the table
    /// has all of it.
    pub(crate) async fn complete_binary_defaults(&mut self, assembler: &mut Assembler) {
        let is_binary = |default: &Option<String>| default.as_ref().is_some_and(|sql| sql.starts_with("0x"));
        for (schema, table) in assembler.all_tables() {
            if table.kind != TableKind::Table || !table.columns.iter().any(|column| is_binary(&column.default)) {
                continue;
            }
            let show = format!("SHOW CREATE TABLE {}", path(Engine::Mysql, schema, &table.name));
            let created =
                self.rows(&show).await.unwrap_or_default().first().map(|row| text(row, 1)).unwrap_or_default();
            let clauses = take_apart(&created, DIALECT).map(|(clauses, _)| clauses).unwrap_or_default();
            for column in table.columns.iter_mut().filter(|column| is_binary(&column.default)) {
                let start = format!("{} ", quote(Engine::Mysql, &column.name));
                let clause = clauses.iter().find(|clause| clause.starts_with(&start));
                column.default = clause.and_then(|clause| default_of(clause)).or(column.default.take());
            }
        }
    }

    pub(super) async fn mysql_structure(&mut self, structure: &mut Structure) -> Result<()> {
        let engine = Engine::Mysql;
        let tables = "SELECT TABLE_NAME, TABLE_TYPE FROM information_schema.TABLES
                      WHERE TABLE_SCHEMA = DATABASE() ORDER BY 1";
        for row in self.rows(tables).await? {
            let (name, kind) = (text(&row, 0), text(&row, 1));
            if kind.ends_with("VIEW") {
                let created = self.rows(&format!("SHOW CREATE VIEW {}", quote(engine, &name))).await?;
                let sql = created.first().map(|row| without_definer(&text(row, 1))).unwrap_or_default();
                structure.objects.push(Object::new(Kind::View, name, sql));
            } else if kind == "SEQUENCE" {
                structure.left_out.push(format!("sequence {name}"));
            } else {
                let created = self.rows(&format!("SHOW CREATE TABLE {}", quote(engine, &name))).await?;
                let sql = created.first().map(|row| without_versions(&text(row, 1))).unwrap_or_default();
                structure.objects.push(table(name, &sql));
            }
        }

        let routines = "SELECT ROUTINE_NAME, ROUTINE_TYPE FROM information_schema.ROUTINES
                        WHERE ROUTINE_SCHEMA = DATABASE() AND ROUTINE_TYPE IN ('FUNCTION', 'PROCEDURE') ORDER BY 1";
        for row in self.rows(routines).await? {
            let (name, what) = (text(&row, 0), text(&row, 1));
            let created = self.rows(&format!("SHOW CREATE {what} {}", quote(engine, &name))).await?;
            let kind = if what == "FUNCTION" { Kind::Function } else { Kind::Procedure };
            match created.first().and_then(|row| optional(row, 2)) {
                Some(sql) => structure.objects.push(Object::new(kind, name, without_definer(&sql))),
                // The server only shows the body to those who may see it.
                None => structure.left_out.push(format!("{} {name}, as this user may not see it", what.to_lowercase())),
            }
        }

        let triggers = "SELECT EVENT_OBJECT_TABLE, TRIGGER_NAME, ACTION_TIMING, EVENT_MANIPULATION, ACTION_STATEMENT
                        FROM information_schema.TRIGGERS WHERE TRIGGER_SCHEMA = DATABASE()
                        ORDER BY EVENT_OBJECT_TABLE, ACTION_TIMING, EVENT_MANIPULATION, ACTION_ORDER";
        for row in self.rows(triggers).await? {
            let (table, name) = (text(&row, 0), text(&row, 1));
            let sql = format!(
                "CREATE TRIGGER {} {} {} ON {} FOR EACH ROW {}",
                quote(engine, &name),
                text(&row, 2),
                text(&row, 3),
                quote(engine, &table),
                text(&row, 4)
            );
            if let Some(object) = structure.objects.iter_mut().find(|object| object.name == table) {
                object.parts.push(Part::new(PartKind::Trigger, name, sql, Place::Apart));
            }
        }

        let events = "SELECT EVENT_NAME FROM information_schema.EVENTS WHERE EVENT_SCHEMA = DATABASE() ORDER BY 1";
        structure.left_out.extend(self.rows(events).await?.iter().map(|row| format!("event {}", text(row, 0))));
        let packages = "SELECT ROUTINE_NAME FROM information_schema.ROUTINES
                        WHERE ROUTINE_SCHEMA = DATABASE() AND ROUTINE_TYPE = 'PACKAGE' ORDER BY 1";
        structure.left_out.extend(self.rows(packages).await?.iter().map(|row| format!("package {}", text(row, 0))));
        Ok(())
    }
}

fn default_of(clause: &str) -> Option<String> {
    let mut tokens = words(clause, DIALECT).into_iter();
    tokens.find(|token| token.kind == TokenKind::Keyword && clause[token.range()].eq_ignore_ascii_case("default"))?;
    tokens.next().map(|token| clause[token.range()].to_owned())
}

/// The names and the clauses of the checks that a table has for itself.
pub(crate) fn mysql_checks(table: &str, sql: &str) -> Vec<(String, String)> {
    let parts = self::table(table.to_owned(), &without_versions(sql)).parts.into_iter();
    parts.filter(|part| part.kind == PartKind::Check).map(|part| (part.name, part.sql)).collect()
}

/// Foreign keys are taken out, as the other table may not be there yet.
pub(super) fn table(name: String, sql: &str) -> Object {
    let Some((clauses, options)) = take_apart(sql, DIALECT) else {
        return Object::new(Kind::Table, name, sql.to_owned());
    };
    let mut parts: Vec<Part> = clauses.into_iter().map(|sql| clause(sql, DIALECT)).collect();
    for part in parts.iter_mut().filter(|part| part.kind == PartKind::ForeignKey) {
        part.place = Place::Added;
    }
    let (options, counter) = without_counter(options);
    let inside = parts.iter().filter(|part| part.place == Place::Inside);
    let lines: Vec<String> = inside.map(|part| format!("    {}", part.sql)).collect();
    let quoted = identifier(Engine::Mysql, &name);
    let sql = format!("CREATE TABLE {quoted} (\n{}\n) {options}", lines.join(",\n"));
    if let Some(counter) = counter {
        let sql = format!("ALTER TABLE {quoted} AUTO_INCREMENT = {counter}");
        parts.push(Part::new(PartKind::Counter, "", sql, Place::Apart));
    }
    parts.push(Part::new(PartKind::Options, "", options, Place::Inside));
    Object { parts, ..Object::new(Kind::Table, name, sql.trim_end().to_owned()) }
}

/// MySQL writes what older versions do not know as `/*!50100 PARTITION BY … */`, and the
/// lexer takes that for a comment.
pub(crate) fn without_versions(sql: &str) -> String {
    let mut plain = String::new();
    for token in tokenize(sql, DIALECT) {
        let text = &sql[token.range()];
        let hidden = text.strip_prefix("/*!").and_then(|text| text.strip_suffix("*/"));
        match hidden.filter(|_| token.kind == TokenKind::Comment) {
            Some(hidden) => plain += hidden.trim_start_matches(|c: char| c.is_ascii_digit()).trim(),
            None => plain += text,
        }
    }
    plain
}

/// Takes the next number out of the options of a table, such as `AUTO_INCREMENT=5`.
pub(crate) fn without_counter(options: &str) -> (String, Option<String>) {
    let tokens = words(options, DIALECT);
    let found = tokens.windows(3).find(|tokens| {
        options[tokens[0].range()].eq_ignore_ascii_case("auto_increment") && tokens[2].kind == TokenKind::Number
    });
    match found {
        Some([first, _, number]) => {
            let rest = format!("{}{}", &options[..first.start], options[number.end..].trim_start());
            (rest.trim().to_owned(), Some(options[number.range()].to_owned()))
        }
        _ => (options.to_owned(), None),
    }
}

/// Views and routines name the user who made them. That user may not exist elsewhere, and
/// only an administrator may name another one.
pub(crate) fn without_definer(sql: &str) -> String {
    let tokens = words(sql, DIALECT);
    let start = tokens.iter().take(6).position(|token| sql[token.range()].eq_ignore_ascii_case("definer"));
    let Some(start) = start.filter(|start| tokens.get(start + 1).is_some_and(|token| &sql[token.range()] == "="))
    else {
        return sql.to_owned();
    };
    // Such as DEFINER=`root`@`%`, or a role without a host.
    let has_host = tokens.get(start + 3).is_some_and(|token| sql[token.range()].starts_with('@'));
    let last = &tokens[if has_host { start + 4 } else { start + 2 }];
    format!("{}{}", &sql[..tokens[start].start], sql[last.end..].trim_start())
}
