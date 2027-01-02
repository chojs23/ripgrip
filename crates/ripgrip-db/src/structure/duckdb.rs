//! DuckDB writes the SQL of a table itself, with what the user has typed and its own way to lay it out. It leaves out the
//! names of constraints, and for a macro it only has the body.

use ripgrip_sql::{Dialect, TokenKind, unquote};

use super::{Kind, Object, Part, PartKind, Place, Structure, clause, take_apart, words};
use crate::{
    DbObject, Engine, ObjectKind, OtherKind, Result, Session, Table, Value,
    catalog::{optional, text},
    change::path,
    complete::identifier,
    edit::literal,
};

const ENGINE: Engine = Engine::DuckDb;
const DIALECT: Dialect = Dialect::DuckDb;

/// How a definition calls the objects: as from inside of their schema, or with it in front.
#[derive(Clone, Copy)]
struct Names<'a> {
    schema: &'a str,
    is_inside: bool,
}

impl Names<'_> {
    fn of(&self, name: &str) -> String {
        if self.is_inside { identifier(ENGINE, name) } else { path(ENGINE, self.schema, name) }
    }

    /// The condition for one object, or for all of the schema.
    fn only(&self, column: &str, name: Option<&str>) -> String {
        let schema = quoted(self.schema);
        let own = format!("database_name = current_database() AND schema_name = {schema}");
        name.map_or_else(|| own.clone(), |name| format!("{own} AND {column} = {}", quoted(name)))
    }
}

fn quoted(text: &str) -> String {
    literal(ENGINE, &Value::Text(text.to_owned()))
}

impl Session {
    pub(super) async fn duckdb_structure(&mut self, structure: &mut Structure) -> Result<()> {
        let schema = structure.schema.name.clone();
        let names = Names { schema: &schema, is_inside: true };
        structure.objects.extend(self.duckdb_types(names, None).await?);
        structure.objects.extend(self.duckdb_sequences(names, None).await?);
        structure.objects.extend(self.duckdb_tables(names, None).await?);
        structure.objects.extend(self.duckdb_views(names, None).await?);
        structure.objects.extend(self.duckdb_macros(names, None).await?);
        Ok(())
    }

    /// The object as statements, for the editor.
    pub(crate) async fn duckdb_object(&mut self, object: &DbObject, kind: &ObjectKind) -> Result<Vec<String>> {
        let names = Names { schema: &object.schema, is_inside: false };
        let only = Some(object.name.as_str());
        let found = match kind {
            ObjectKind::Routine { .. } => self.duckdb_macros(names, only).await?,
            _ => {
                let tables = self.duckdb_tables(names, only).await?;
                if tables.is_empty() { self.duckdb_views(names, only).await? } else { tables }
            }
        };
        Ok(statements(&found))
    }

    pub(crate) async fn duckdb_other(
        &mut self,
        object: &DbObject,
        kind: OtherKind,
        table: &str,
    ) -> Result<Vec<String>> {
        let names = Names { schema: &object.schema, is_inside: false };
        let only = Some(object.name.as_str());
        match kind {
            OtherKind::Type => Ok(statements(&self.duckdb_types(names, only).await?)),
            OtherKind::Sequence => Ok(statements(&self.duckdb_sequences(names, only).await?)),
            OtherKind::Trigger => {
                let tables = self.duckdb_tables(names, Some(table)).await?;
                let triggers = tables.iter().flat_map(|table| table.parts(PartKind::Trigger));
                Ok(triggers.filter(|part| part.name == object.name).map(|part| part.sql.clone()).collect())
            }
            OtherKind::Check => {
                let parts = self.duckdb_parts(&object.schema, table).await?;
                let checks = parts.iter().filter(|part| part.kind == PartKind::Check && part.name == object.name);
                Ok(checks.map(|part| format!("ALTER TABLE {} ADD {}", names.of(table), part.sql)).collect())
            }
            _ => Ok(Vec::new()),
        }
    }

    // ------------------------------------------------------------------------
    // Tables and views
    // ------------------------------------------------------------------------

    async fn duckdb_tables(&mut self, names: Names<'_>, only: Option<&str>) -> Result<Vec<Object>> {
        let (schema, of_table) = (names.schema, names.only("table_name", only));
        let sql = format!(
            "SELECT table_name, sql, comment FROM duckdb_tables() WHERE {of_table} AND NOT temporary AND NOT internal
             ORDER BY table_name"
        );
        let mut tables = Vec::new();
        for row in self.rows(&sql).await? {
            let name = text(&row, 0);
            let mut table = table(names.of(&name), name, &text(&row, 1), names);
            table.parts.extend(comment("TABLE", &names.of(&table.name), "", optional(&row, 2)));
            tables.push(table);
        }
        let mut add = |table: &str, part: Option<Part>| {
            if let Some(object) = tables.iter_mut().find(|object| object.name == table) {
                object.parts.extend(part);
            }
        };

        let sql = format!(
            "SELECT table_name, column_name, comment FROM duckdb_columns()
             WHERE {of_table} AND comment IS NOT NULL ORDER BY table_name, column_index"
        );
        for row in self.rows(&sql).await? {
            let (table, column) = (text(&row, 0), text(&row, 1));
            let path = format!("{}.{}", names.of(&table), identifier(ENGINE, &column));
            add(&table, comment("COLUMN", &path, &column, optional(&row, 2)));
        }
        let sql = format!(
            "SELECT table_name, index_name, sql, comment FROM duckdb_indexes()
             WHERE {of_table} AND sql IS NOT NULL ORDER BY table_name, index_name"
        );
        for row in self.rows(&sql).await? {
            let (table, index) = (text(&row, 0), text(&row, 1));
            let sql = on_table(&text(&row, 2), &names.of(&table));
            add(&table, Some(Part::new(PartKind::Index, index.clone(), sql, Place::Apart)));
            let path = names.of(&index);
            add(&table, comment("INDEX", &path, &format!("COMMENT ON INDEX {index}"), optional(&row, 3)));
        }
        let sql = format!(
            "SELECT table_name, trigger_name, sql FROM duckdb_triggers()
             WHERE database_name = current_database() AND schema_name = {} ORDER BY table_name, trigger_name",
            quoted(schema)
        );
        for row in self.rows(&sql).await? {
            let table = text(&row, 0);
            let sql = on_table(&text(&row, 2), &names.of(&table));
            add(&table, Some(Part::new(PartKind::Trigger, text(&row, 1), sql, Place::Apart)));
        }
        Ok(tables)
    }

    async fn duckdb_views(&mut self, names: Names<'_>, only: Option<&str>) -> Result<Vec<Object>> {
        let sql = format!(
            "SELECT view_name, sql, comment FROM duckdb_views() WHERE {} ORDER BY view_name",
            // Those of the system are in a database of their own.
            names.only("view_name", only).replacen(
                "database_name = current_database()",
                "database_name IN (current_database(), 'system') AND NOT temporary",
                1
            )
        );
        let mut views = Vec::new();
        for row in self.rows(&sql).await? {
            let name = text(&row, 0);
            let sql = with_name(&text(&row, 1), "VIEW", &names.of(&name));
            let mut view = Object::new(Kind::View, name, sql);
            view.parts.extend(comment("VIEW", &names.of(&view.name), "", optional(&row, 2)));
            views.push(view);
        }
        let sql = format!(
            "SELECT table_name, column_name, comment FROM duckdb_columns()
             WHERE {} AND comment IS NOT NULL ORDER BY table_name, column_index",
            names.only("table_name", only)
        );
        for row in self.rows(&sql).await? {
            let (view, column) = (text(&row, 0), text(&row, 1));
            if let Some(object) = views.iter_mut().find(|object| object.name == view) {
                let path = format!("{}.{}", names.of(&view), identifier(ENGINE, &column));
                object.parts.extend(comment("COLUMN", &path, &column, optional(&row, 2)));
            }
        }
        Ok(views)
    }

    /// What can be changed about a table. The server knows more about its constraints than the text of the table.
    pub(super) async fn duckdb_parts(&mut self, schema: &str, table: &str) -> Result<Vec<Part>> {
        let names = Names { schema, is_inside: false };
        let sql = format!(
            "SELECT constraint_type, constraint_name, constraint_text FROM duckdb_constraints()
             WHERE {} AND constraint_type <> 'NOT NULL' ORDER BY constraint_index",
            names.only("table_name", Some(table))
        );
        let constraint = |row: &Vec<Value>| {
            let kind = match text(row, 0).as_str() {
                "FOREIGN KEY" => PartKind::ForeignKey,
                "CHECK" => PartKind::Check,
                _ => PartKind::Key,
            };
            Part::new(kind, text(row, 1), text(row, 2), Place::Inside)
        };
        let mut parts: Vec<Part> = self.rows(&sql).await?.iter().map(constraint).collect();
        let tables = self.duckdb_tables(names, Some(table)).await?;
        parts.extend(tables.into_iter().flat_map(|table| table.parts).filter(|part| part.place == Place::Apart));
        Ok(parts)
    }

    /// The table as it was made, for a new one in its place. Also gives its columns what the catalog leaves out.
    pub(super) async fn duckdb_stored(&mut self, schema: &str, table: &mut Table) -> Result<Option<Object>> {
        let names = Names { schema, is_inside: false };
        let stored = self.duckdb_tables(names, Some(&table.name)).await?.pop();
        for column in stored.iter().flat_map(|stored| stored.parts(PartKind::Column)) {
            if let Some(info) = table.columns.iter_mut().find(|info| info.name == column.name) {
                info.attributes = attributes(&column.sql);
            }
        }
        Ok(stored)
    }

    // ------------------------------------------------------------------------
    // The rest
    // ------------------------------------------------------------------------

    async fn duckdb_types(&mut self, names: Names<'_>, only: Option<&str>) -> Result<Vec<Object>> {
        let sql = format!(
            "SELECT type_name, comment FROM duckdb_types() WHERE {} AND NOT internal ORDER BY type_oid",
            names.only("type_name", only)
        );
        let found = self.rows(&sql).await?;
        if found.is_empty() {
            return Ok(Vec::new());
        }
        // The catalog only says `STRUCT` or `ENUM`.
        let whole = |row: &Vec<Value>| format!("typeof(NULL::{})", path(ENGINE, names.schema, &text(row, 0)));
        let whole: Vec<String> = found.iter().map(whole).collect();
        let whole = self.rows(&format!("SELECT {}", whole.join(", "))).await?;
        let types = found.iter().enumerate().map(|(index, row)| {
            let name = text(row, 0);
            let definition = whole.first().map(|row| text(row, index)).unwrap_or_default();
            let sql = format!("CREATE TYPE {} AS {definition}", names.of(&name));
            let parts = comment("TYPE", &names.of(&name), "", optional(row, 1)).into_iter().collect();
            Object { parts, ..Object::new(Kind::Type, name, sql) }
        });
        Ok(types.collect())
    }

    async fn duckdb_sequences(&mut self, names: Names<'_>, only: Option<&str>) -> Result<Vec<Object>> {
        // Its own SQL starts at the next number, so two would differ as soon as somebody uses one.
        let sql = format!(
            "SELECT sequence_name, 'INCREMENT BY ' || increment_by || ' MINVALUE ' || min_value
                    || ' MAXVALUE ' || max_value || ' START ' || start_value || CASE WHEN cycle THEN ' CYCLE' ELSE '' END,
                    last_value, comment
             FROM duckdb_sequences() WHERE {} AND NOT temporary ORDER BY sequence_name",
            names.only("sequence_name", only)
        );
        let sequence = |row: &Vec<Value>| {
            let name = text(row, 0);
            let path = names.of(&name);
            let mut sequence = Object::new(Kind::Sequence, name, format!("CREATE SEQUENCE {path} {}", text(row, 1)));
            sequence.parts.extend(comment("SEQUENCE", &path, "", optional(row, 3)));
            sequence.parts.extend(optional(row, 2).map(|last| {
                let sql = format!("SELECT setval({}, {last})", quoted(&path));
                Part::new(PartKind::Counter, "", sql, Place::Apart)
            }));
            sequence
        };
        Ok(self.rows(&sql).await?.iter().map(sequence).collect())
    }

    async fn duckdb_macros(&mut self, names: Names<'_>, only: Option<&str>) -> Result<Vec<Object>> {
        let sql = format!(
            "SELECT function_name, function_type = 'table_macro', macro_definition,
                    array_to_string(list_transform(list_zip(parameters, parameter_types),
                                                   lambda x: concat_ws(' ', x[1], x[2])), ', '),
                    array_to_string(parameters, chr(31)), comment
             FROM duckdb_functions()
             WHERE {} AND NOT internal AND function_type IN ('macro', 'table_macro') ORDER BY function_oid",
            names.only("function_name", only)
        );
        // Each row is one variant. Those of a macro stand together.
        let variants = self.rows(&sql).await?;
        let mut macros = Vec::new();
        for rows in variants.chunk_by(|a, b| a[..2] == b[..2]) {
            let (name, is_table) = (text(&rows[0], 0), text(&rows[0], 1) == "true");
            let parameters = |row: &Vec<Value>| -> Vec<String> {
                text(row, 4).split('\x1f').filter(|name| !name.is_empty()).map(str::to_owned).collect()
            };
            let most = rows.iter().map(|row| parameters(row).len()).max().unwrap_or_default();
            let call =
                format!("SELECT * FROM {}({})", path(ENGINE, names.schema, &name), vec!["NULL"; most + 1].join(", "));
            let call = if is_table { call } else { call.replacen("* FROM ", "", 1) };
            let known = self.macro_signatures(&call);
            let variant = |(index, row): (usize, &Vec<Value>)| {
                let signature = known.get(index).filter(|_| known.len() == rows.len());
                let signature = signature.and_then(|signature| with_quotes(signature, &parameters(row)));
                let signature = signature.unwrap_or_else(|| text(row, 3));
                format!("({signature}) AS {}{}", if is_table { "TABLE " } else { "" }, text(row, 2))
            };
            let all: Vec<String> = rows.iter().enumerate().map(variant).collect();
            let sql = format!("CREATE FUNCTION {}{}", names.of(&name), all.join(",\n    "));
            let what = if is_table { "MACRO TABLE" } else { "MACRO" };
            let comment = comment(what, &names.of(&name), "", rows.first().and_then(|row| optional(row, 5)));
            macros.push(Object { parts: comment.into_iter().collect(), ..Object::new(Kind::Function, name, sql) });
        }
        Ok(macros)
    }
}

/// `a, b c := 1` with quotes around the names that need them. DuckDB leaves them out there.
fn with_quotes(signature: &str, parameters: &[String]) -> Option<String> {
    let mut rest = signature;
    let mut quoted = Vec::new();
    for (index, name) in parameters.iter().enumerate() {
        rest = rest.strip_prefix(name.as_str())?;
        let end = match parameters.get(index + 1) {
            Some(next) => rest.find(&format!(", {next}"))?,
            None => rest.len(),
        };
        quoted.push(format!("{}{}", identifier(ENGINE, name), &rest[..end]));
        rest = rest[end..].trim_start_matches(", ");
    }
    Some(quoted.join(", "))
}

/// What creates the objects, with all that belongs to them except for the position of a sequence.
fn statements(objects: &[Object]) -> Vec<String> {
    let parts = |object: &Object| -> Vec<String> {
        let parts = object.parts.iter().filter(|part| part.place == Place::Apart && part.kind != PartKind::Counter);
        parts.map(|part| part.sql.clone()).collect()
    };
    objects.iter().flat_map(|object| std::iter::once(object.sql.clone()).chain(parts(object))).collect()
}

fn comment(what: &str, path: &str, name: &str, comment: Option<String>) -> Option<Part> {
    let comment = comment.filter(|comment| !comment.is_empty())?;
    let sql = format!("COMMENT ON {what} {path} IS {}", quoted(&comment));
    Some(Part::new(PartKind::Comment, name, sql, Place::Apart))
}

/// One line for each column and each constraint. DuckDB writes all of them into one.
fn table(path: String, name: String, sql: &str, names: Names) -> Object {
    let Some((clauses, _)) = take_apart(sql, DIALECT) else { return Object::new(Kind::Table, name, sql.to_owned()) };
    let clauses = clauses.into_iter().map(|clause| own_target(clause, names));
    let clauses: Vec<String> = clauses.collect();
    let parts = clauses.iter().map(|sql| clause(sql, DIALECT)).collect();
    let sql = format!("CREATE TABLE {path} (\n    {}\n)", clauses.join(",\n    "));
    Object { parts, ..Object::new(Kind::Table, name, sql) }
}

/// A foreign key never leaves the schema, but DuckDB writes it in front of the table anyway.
fn own_target(clause: &str, names: Names) -> String {
    let tokens = words(clause, DIALECT);
    let is_word = |index: usize, word: &str| {
        tokens.get(index).is_some_and(|token| clause[token.range()].eq_ignore_ascii_case(word))
    };
    if !is_word(0, "FOREIGN") {
        return clause.to_owned();
    }
    let target = (0..tokens.len()).find(|index| is_word(*index, "REFERENCES")).map(|index| index + 1);
    let last = target.map(|first| if is_word(first + 1, ".") { first + 2 } else { first });
    let name = last.and_then(|last| tokens.get(last)).map(|token| unquote(&clause[token.range()]));
    name.map_or_else(|| clause.to_owned(), |name| with_name(clause, "REFERENCES", &names.of(&name)))
}

/// The trigger or the index on another table.
pub(crate) fn on_table(sql: &str, table: &str) -> String {
    with_name(sql, "ON", table)
}

/// Another name behind the first `word`, without the semicolon that DuckDB puts at the end.
fn with_name(sql: &str, word: &str, name: &str) -> String {
    let sql = sql.trim_end().trim_end_matches(';');
    let tokens = words(sql, DIALECT);
    let is_word = |index: &usize| {
        tokens[*index].kind != TokenKind::QuotedIdent && sql[tokens[*index].range()].eq_ignore_ascii_case(word)
    };
    let Some(first) = (0..tokens.len()).find(is_word).map(|index| index + 1).filter(|first| *first < tokens.len())
    else {
        return sql.to_owned();
    };
    let mut last = first;
    while last + 2 < tokens.len() && &sql[tokens[last + 1].range()] == "." {
        last += 2;
    }
    format!("{}{name}{}", &sql[..tokens[first].start], &sql[tokens[last].end..])
}

/// `COLLATE name` and `GENERATED ALWAYS AS (…)` of a column.
fn attributes(sql: &str) -> Option<String> {
    let tokens = words(sql, DIALECT);
    let (mut found, mut depth) = (Vec::new(), 0usize);
    let text = |index: usize| tokens.get(index).map_or("", |token| &sql[token.range()]);
    let mut index = 1;
    while index < tokens.len() {
        match text(index) {
            "(" => depth += 1,
            ")" => depth = depth.saturating_sub(1),
            word if depth == 0 && word.eq_ignore_ascii_case("collate") => {
                let start = tokens[index].start;
                index += 1;
                while text(index + 1) == "." {
                    index += 2;
                }
                found.push(&sql[start..tokens.get(index)?.end]);
            }
            // Only `NOT NULL` could follow, and a computed column has none.
            word if depth == 0 && word.eq_ignore_ascii_case("generated") => {
                found.push(&sql[tokens[index].start..]);
                break;
            }
            _ => {}
        }
        index += 1;
    }
    (!found.is_empty()).then(|| found.join(" "))
}
