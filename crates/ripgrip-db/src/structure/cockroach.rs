use std::collections::{HashMap, HashSet};

use ripgrip_sql::{Dialect, Token, TokenKind, split, tokenize, unquote};

use super::{Kind, Object, Part, PartKind, Place, Structure, clause, take_apart, words};
use crate::{
    Engine, Result, Session, TableKind, Value,
    catalog::text,
    complete::identifier,
    ddl::DbObject,
    edit::{literal, qualified},
};

const ENGINE: Engine = Engine::Cockroach;
const DIALECT: Dialect = Dialect::Postgres;

impl Session {
    /// Types and sequences are described like those of PostgreSQL. For the rest, the server has the whole
    /// SQL, which knows more than the system tables.
    pub(super) async fn cockroach_structure(&mut self, structure: &mut Structure) -> Result<()> {
        let name = literal(ENGINE, &Value::Text(structure.schema.name.clone()));
        let own = |namespace: &str| format!("{namespace} = (SELECT oid FROM pg_namespace WHERE nspname = {name})");
        self.postgres_types(&own("t.typnamespace"), structure).await?;
        self.postgres_sequences(&own("c.relnamespace"), structure).await?;

        let names = format!(
            "SELECT current_database(), c.relname FROM pg_class c WHERE {}
             UNION SELECT current_database(), t.typname FROM pg_type t WHERE {}
             UNION SELECT current_database(), p.proname FROM pg_proc p WHERE {}",
            own("c.relnamespace"),
            own("t.typnamespace"),
            own("p.pronamespace")
        );
        let names = self.rows(&names).await?;
        let inside = Inside {
            database: names.first().map(|row| text(row, 0)).unwrap_or_default(),
            schema: structure.schema.name.clone(),
            names: names.iter().map(|row| text(row, 1)).collect(),
        };

        for column in structure.schema.tables.iter_mut().flat_map(|table| &mut table.columns) {
            column.type_name = inside.plain(&column.type_name);
            column.default = column.default.as_ref().map(|sql| inside.plain(sql));
        }

        let mut triggers = self.triggers(&own("c.relnamespace")).await?;
        let relations = structure.schema.tables.iter().map(|table| (table.name.clone(), table.kind));
        for (name, kind) in relations.collect::<Vec<_>>() {
            let path = qualified(ENGINE, &inside.schema, &name);
            // Somebody else can have dropped it a moment ago.
            let Some(sql) = self.created(&format!("TABLE {path}")).await? else { continue };
            let sql = inside.plain(&sql);
            let mut object = match kind {
                TableKind::View => Object::new(Kind::View, name, sql.trim_end_matches(';').to_owned()),
                TableKind::MaterializedView => Object::new(Kind::MaterializedView, name, without_hidden_name(&sql)),
                TableKind::Table | TableKind::ForeignTable => table(name, &sql),
            };
            for trigger in triggers.remove(&object.name).unwrap_or_default() {
                if let Some(sql) = self.created_trigger(&trigger, &path).await? {
                    object.parts.push(Part::new(PartKind::Trigger, trigger, inside.plain(&sql), Place::Apart));
                }
            }
            structure.objects.push(object);
        }
        self.numbers_of_identity(&own("c.relnamespace"), structure).await?;

        let routines = format!(
            "SELECT p.proname, oidvectortypes(p.proargtypes), p.prokind, pg_get_functiondef(p.oid)
             FROM pg_proc p WHERE p.prokind <> 'a' AND {} ORDER BY 1, 2",
            own("p.pronamespace")
        );
        for row in self.rows(&routines).await? {
            let kind = if text(&row, 2) == "p" { Kind::Procedure } else { Kind::Function };
            let sql = inside.plain(text(&row, 3).trim_end()).replacen("CREATE ", "CREATE OR REPLACE ", 1);
            structure.objects.push(Object { arguments: text(&row, 1), ..Object::new(kind, text(&row, 0), sql) });
        }
        let policies = format!(
            "SELECT 'row security policy ' || y.polname || ' on ' || c.relname
             FROM pg_policy y JOIN pg_class c ON c.oid = y.polrelid WHERE {} ORDER BY 1",
            own("c.relnamespace")
        );
        // They are new in version 25.
        if let Ok(policies) = self.rows(&policies).await {
            structure.left_out.extend(policies.iter().map(|row| text(row, 0)));
        }
        Ok(())
    }

    /// The SQL that the server has for one table or view, and for its triggers.
    pub(crate) async fn cockroach_relation(&mut self, object: &DbObject, kind: TableKind) -> Result<Vec<String>> {
        let path = qualified(ENGINE, &object.schema, &object.name);
        let Some(sql) = self.created(&format!("TABLE {path}")).await? else { return Ok(Vec::new()) };
        let mut statements = match kind {
            TableKind::MaterializedView => vec![without_hidden_name(&sql)],
            _ => split(&sql, DIALECT).into_iter().map(|statement| sql[statement.range].to_owned()).collect(),
        };
        let of_table = format!("c.oid = {}::regclass", literal(ENGINE, &Value::Text(path.clone())));
        for trigger in self.triggers(&of_table).await?.into_values().flatten() {
            statements.extend(self.created_trigger(&trigger, &path).await?);
        }
        Ok(statements)
    }

    pub(crate) async fn created(&mut self, what: &str) -> Result<Option<String>> {
        Ok(self.rows(&format!("SHOW CREATE {what}")).await?.first().map(|row| text(row, 1)))
    }

    /// The names of the triggers by the names of their tables.
    async fn triggers(&mut self, of_table: &str) -> Result<HashMap<String, Vec<String>>> {
        let names = format!(
            "SELECT c.relname, t.tgname FROM pg_trigger t INNER HASH JOIN pg_class c ON c.oid = t.tgrelid
             WHERE NOT t.tgisinternal AND {of_table} ORDER BY 1, 2"
        );
        let mut triggers: HashMap<String, Vec<String>> = HashMap::new();
        for row in self.rows(&names).await? {
            triggers.entry(text(&row, 0)).or_default().push(text(&row, 1));
        }
        Ok(triggers)
    }

    async fn created_trigger(&mut self, name: &str, table: &str) -> Result<Option<String>> {
        let sql = self.created(&format!("TRIGGER {} ON {table}", identifier(ENGINE, name))).await?;
        Ok(sql.map(|sql| sql.trim_end_matches(';').to_owned()))
    }

    /// Where the columns that number themselves go on.
    async fn numbers_of_identity(&mut self, own: &str, structure: &mut Structure) -> Result<()> {
        let counters = format!(
            "SELECT t.relname, quote_literal(quote_ident(c.relname)), v.last_value
             FROM pg_class c
             JOIN pg_depend d ON d.objid = c.oid AND d.deptype = 'i'
             JOIN pg_class t ON t.oid = d.refobjid
             JOIN pg_namespace n ON n.oid = c.relnamespace
             JOIN pg_sequences v ON v.schemaname = n.nspname AND v.sequencename = c.relname
             WHERE c.relkind = 'S' AND v.last_value IS NOT NULL AND {own} ORDER BY 1"
        );
        for row in self.rows(&counters).await? {
            let table = text(&row, 0);
            let sql = format!("SELECT setval({}, {})", text(&row, 1), text(&row, 2));
            if let Some(object) = structure.objects.iter_mut().find(|object| object.name == table) {
                object.parts.push(Part::new(PartKind::Counter, "", sql, Place::Apart));
            }
        }
        Ok(())
    }
}

/// The server writes names with their schema, and often with the database.
struct Inside {
    database: String,
    schema: String,
    /// Everything that the schema has, so that a column does not lose a table with the name of the schema.
    names: HashSet<String>,
}

impl Inside {
    /// The SQL as from inside of the schema.
    fn plain(&self, sql: &str) -> String {
        let tokens = tokenize(sql, DIALECT);
        let name = |index: usize| {
            let token = tokens.get(index)?;
            let is_name = matches!(token.kind, TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Keyword);
            is_name.then(|| unquote(&sql[token.range()]))
        };
        let is_dot = |index: usize| tokens.get(index).is_some_and(|token| &sql[token.range()] == ".");
        let is = |index: usize, wanted: &str| name(index).is_some_and(|name| name == wanted) && is_dot(index + 1);
        let is_own = |index: usize| name(index).is_some_and(|name| self.names.contains(&name));

        let mut plain = String::with_capacity(sql.len());
        let mut index = 0;
        while let Some(token) = tokens.get(index) {
            if is(index, &self.database) && is(index + 2, &self.schema) {
                index += 4;
                continue;
            }
            let follows_dot = index > 0 && is_dot(index - 1);
            if !follows_dot && is(index, &self.schema) && is_own(index + 2) {
                index += 2;
                continue;
            }
            plain += &self.plain_string(sql, &tokens, index).unwrap_or_else(|| sql[token.range()].to_owned());
            index += 1;
        }
        plain
    }

    /// The body of a routine, or a name as in `nextval('shop.orders_id_seq'::REGCLASS)`.
    fn plain_string(&self, sql: &str, tokens: &[Token], index: usize) -> Option<String> {
        let token = tokens.get(index).filter(|token| token.kind == TokenKind::String)?;
        let text = &sql[token.range()];
        if let Some(rest) = text.strip_prefix('$') {
            let quote = &text[..rest.find('$')? + 2];
            let body = text.strip_prefix(quote)?.strip_suffix(quote)?;
            return Some(format!("{quote}{}{quote}", self.plain(body)));
        }
        let rest = sql[token.end..].trim_start().trim_start_matches(':').trim_start();
        let is_name = rest.get(..8).is_some_and(|word| word.eq_ignore_ascii_case("regclass"));
        let name = text.strip_prefix('\'')?.strip_suffix('\'')?;
        is_name.then(|| format!("'{}'", self.plain(name)))
    }
}

/// Whether the server has added this column by itself, and will do so again.
fn is_added(column: &Part) -> bool {
    let is_hidden = column.sql.contains(" NOT VISIBLE ");
    let numbers_rows = column.name.starts_with("rowid") && column.sql.ends_with("DEFAULT unique_rowid()");
    is_hidden && (numbers_rows || column.name.starts_with("crdb_internal_"))
}

pub(super) fn table(name: String, sql: &str) -> Object {
    let mut statements = split(sql, DIALECT).into_iter().map(|statement| &sql[statement.range]);
    let create = statements.next().unwrap_or_default();
    let Some((clauses, options)) = take_apart(create, DIALECT) else {
        return Object::new(Kind::Table, name, create.to_owned());
    };
    let quoted = identifier(ENGINE, &name);
    let (mut parts, mut families, mut added) = (Vec::new(), Vec::new(), Vec::new());
    for sql in clauses {
        let tokens = words(sql, DIALECT);
        let word = |index: usize| tokens.get(index).map_or("", |token| &sql[token.range()]);
        // How columns are stored together. It can only be chosen for a new table, and is no difference that
        // anybody has to know of.
        if word(0) == "FAMILY" {
            families.push(sql);
            continue;
        }
        let index = (0..2).find(|index| word(*index) == "INDEX" && tokens.len() > index + 2);
        if let Some(index) = index {
            let rest = &sql[tokens[index + 2].start..];
            let made = format!("CREATE {} ON {quoted} {rest}", &sql[..tokens[index + 1].end]);
            parts.push(Part::new(PartKind::Index, unquote(word(index + 1)), made, Place::Apart));
            continue;
        }
        let mut part = clause(sql, DIALECT);
        if part.kind == PartKind::Column && is_added(&part) {
            added.push(part.name);
            continue;
        }
        let names_added = tokens.iter().any(|token| added.iter().any(|name| *name == unquote(&sql[token.range()])));
        if part.kind == PartKind::Key && names_added {
            continue;
        }
        if part.kind == PartKind::ForeignKey {
            // The other table may not be there yet.
            part.place = Place::Added;
        }
        parts.push(part);
    }
    let inside = parts.iter().filter(|part| part.place == Place::Inside).map(|part| part.sql.as_str());
    let families = families.into_iter().filter(|family| !added.iter().any(|name| family.contains(name.as_str())));
    let lines: Vec<String> = inside.chain(families).map(|sql| format!("    {sql}")).collect();
    let columns = if lines.is_empty() { " ()".to_owned() } else { format!(" (\n{}\n)", lines.join(",\n")) };
    let sql = format!("CREATE TABLE {quoted}{columns} {options}").trim_end().to_owned();
    parts.push(Part::new(PartKind::Options, "", options, Place::Inside));
    for sql in statements.filter(|sql| sql.starts_with("COMMENT ON ")) {
        let on = sql.split(" IS ").next().unwrap_or_default();
        let name = match on.strip_prefix("COMMENT ON COLUMN ") {
            Some(column) => {
                words(column, DIALECT).last().map(|name| unquote(&column[name.range()])).unwrap_or_default()
            }
            None if on.starts_with("COMMENT ON TABLE ") => String::new(),
            None => on.to_owned(),
        };
        parts.push(Part::new(PartKind::Comment, name, sql, Place::Apart));
    }
    Object { parts, ..Object::new(Kind::Table, name, sql) }
}

/// The names of a materialized view have one for the number of the row, which the server would not take back.
fn without_hidden_name(sql: &str) -> String {
    let sql = sql.trim_end_matches(';');
    let Some((names, rest)) = take_apart(sql, DIALECT) else { return sql.to_owned() };
    let Some(open) = sql.find('(') else { return sql.to_owned() };
    let names: Vec<&str> = names.into_iter().filter(|name| *name != "rowid").collect();
    format!("{}({}) {rest}", &sql[..open], names.join(", "))
}
