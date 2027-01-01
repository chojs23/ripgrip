//! Finds the rows that an `UPDATE` or a `DELETE` is about to change.
//!
//! The query for them is made of the parts of the statement itself, so it finds the same rows for the
//! same reasons. Where it could find others, there is no query.

use std::collections::BTreeSet;

use crate::{
    Dialect,
    outline::{Clause, ClauseKind, Origin, Outline, Query, Role, Source, Span},
    split,
};

/// These give another answer each time, or do something. Asking for the rows would then not find those that
/// the statement finds, or do it twice.
///
/// The functions for the time are not here, although it goes on. More rows can match a moment later, and
/// the number of changed rows tells that.
const RESTLESS: &[&str] = &[
    "benchmark",
    "crypt_gen_random",
    "dblink",
    "dblink_exec",
    "dbms_random",
    "gen_random_bytes",
    "gen_random_uuid",
    "get_lock",
    "load_extension",
    "newid",
    "newsequentialid",
    "nextval",
    "pg_cancel_backend",
    "pg_sleep",
    "pg_terminate_backend",
    "rand",
    "random",
    "random_normal",
    "randomblob",
    "release_lock",
    "set_config",
    "setval",
    "sleep",
    "sys_guid",
    "unique_rowid",
    "uuid",
    "uuid_generate_v1",
    "uuid_generate_v4",
    "uuid_short",
    "uuidv4",
    "uuidv7",
];

/// How many conditions go into one query. SQLite gives up on a thousand of them.
const CONDITIONS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowsBefore {
    pub deletes: bool,
    /// The name of the table, after those of what it is in.
    pub table: Vec<String>,
    /// The columns that an `UPDATE` sets.
    pub columns: BTreeSet<String>,
    /// What is called to find the rows, in lower case.
    pub functions: BTreeSet<String>,
    dialect: Dialect,
    with: String,
    top: String,
    /// What the statement calls the table.
    label: String,
    from: String,
    /// A row matches one of them. Without any, all rows do.
    conditions: Vec<String>,
    /// The order and the limit.
    end: String,
    has_limit: bool,
}

impl RowsBefore {
    /// `None` if the statement neither updates nor deletes, or the reason why nobody can tell the rows.
    pub fn new(sql: &str, dialect: Dialect) -> Option<Result<Self, &'static str>> {
        let statements = split(sql, dialect);
        let [statement] = &statements[..] else { return None };
        let outline = Outline::new(sql, statement.range.clone(), dialect)?;
        if !outline.is_any(0, &["WITH", "UPDATE", "DELETE"]) {
            return None;
        }
        // The queries of `WITH` are not in another one either, but they come first.
        let outer = (0..outline.queries.len()).filter(|&query| outline.queries[query].parent.is_none());
        let main = outer.max_by_key(|&query| outline.queries[query].span.start)?;
        let start = outline.queries[main].span.start;
        outline.is_any(start, &["UPDATE", "DELETE"]).then(|| Reader { outline: &outline, main }.read(dialect))
    }

    /// Takes the rows of another statement in. `false` if they have to be read on their own.
    pub fn add(&mut self, other: &Self) -> bool {
        let is_simple = |rows: &Self| rows.top.is_empty() && rows.end.is_empty() && !rows.conditions.is_empty();
        let is_same = (&self.with, &self.label, &self.from) == (&other.with, &other.label, &other.from);
        if !is_same || !is_simple(self) || !is_simple(other) {
            return false;
        }
        self.deletes |= other.deletes;
        self.columns.extend(other.columns.iter().cloned());
        self.functions.extend(other.functions.iter().cloned());
        self.conditions.extend(other.conditions.iter().cloned());
        true
    }

    /// Queries for all columns of the rows, which also keep others from changing them until the end of
    /// the transaction. Each returns `most` rows at the most, or as many as the statement itself takes.
    pub fn queries(&self, most: usize) -> Vec<String> {
        let parts: Vec<&[String]> = match self.conditions.is_empty() {
            true => vec![&[]],
            false => self.conditions.chunks(CONDITIONS).collect(),
        };
        parts.into_iter().map(|conditions| self.query(conditions, most)).collect()
    }

    fn query(&self, conditions: &[String], most: usize) -> String {
        let Self { with, label, from, .. } = self;
        let is_mssql = self.dialect == Dialect::TSql;
        let top = match self.top.is_empty() && is_mssql {
            true => format!("TOP ({most}) "),
            false => self.top.clone(),
        };
        let mut sql = format!("{with}SELECT {top}{label}.*\nFROM {from}");
        match conditions {
            [] => {}
            [condition] => sql += &format!("\nWHERE {condition}"),
            several => {
                let several: Vec<String> = several.iter().map(|condition| format!("({condition})")).collect();
                sql += &format!("\nWHERE {}", several.join("\nOR "));
            }
        }
        if !self.end.is_empty() {
            sql += &format!("\n{}", self.end);
        }
        // Oracle does not lock the rows of a query that has one.
        if !self.has_limit && !is_mssql && self.dialect != Dialect::Oracle {
            sql += &format!("\nLIMIT {most}");
        }
        match self.dialect {
            // An `UPDATE` does not hold up others that only refer to the row either.
            Dialect::Postgres if !self.deletes => sql += &format!("\nFOR NO KEY UPDATE OF {label}"),
            Dialect::Postgres => sql += &format!("\nFOR UPDATE OF {label}"),
            Dialect::Mysql | Dialect::Oracle => sql += "\nFOR UPDATE",
            // SQL Server has it next to the table, and SQLite locks the whole file.
            _ => {}
        }
        sql
    }
}

/// The table that is written to.
struct Target {
    names: Vec<usize>,
    label: usize,
    /// The first token after it and its alias.
    end: usize,
}

struct Reader<'a> {
    outline: &'a Outline<'a>,
    main: usize,
}

impl Reader<'_> {
    fn query(&self) -> &Query {
        &self.outline.queries[self.main]
    }

    fn clause(&self, kind: ClauseKind) -> Option<&Clause> {
        self.query().clauses.iter().find(|clause| clause.kind == kind && !clause.body.is_empty())
    }

    fn read(&self, dialect: Dialect) -> Result<RowsBefore, &'static str> {
        let outline = self.outline;
        let start = self.query().span.start;
        let writes = |query: &Query| outline.is_any(query.span.start, &["INSERT", "REPLACE", "UPDATE", "DELETE"]);
        let mut others = outline.queries.iter().enumerate().filter(|(index, _)| *index != self.main);
        // One that is not known can be a `MERGE`.
        if others.any(|(_, query)| writes(query)) || outline.ctes.iter().any(|cte| cte.query.is_none()) {
            return Err("another part of it writes too");
        }
        let deletes = outline.is(start, "DELETE");
        let written = self.clause(ClauseKind::Target).or_else(|| self.clause(ClauseKind::Other).filter(|_| deletes));
        let (head, written) = written.map(|clause| (clause.head.clone(), clause.body.clone())).unwrap_or_default();
        let top = head.clone().find(|&index| dialect == Dialect::TSql && outline.is(index, "TOP"));
        let top = top.map(|top| outline.slice(&(top..outline.top_end(top).min(head.end))).to_owned() + " ");
        let top = top.unwrap_or_default();

        let (target, tables) = self.tables(written, dialect)?;
        if let [name] = target.names[..]
            && outline.cte(&outline.name(name), name).is_some()
        {
            return Err("it writes to a query, and not to a table");
        }
        let has = |kind| self.query().clauses.iter().any(|clause| clause.kind == kind);
        let has_limit = has(ClauseKind::Limit);
        let is_exact = has(ClauseKind::Order) || deletes || dialect == Dialect::Mysql;
        if !deletes && !top.is_empty() || has_limit && !is_exact {
            return Err("it only changes some of the rows that match");
        }

        let ends = self.query().clauses.iter();
        let ends: Vec<&Clause> =
            ends.filter(|clause| matches!(clause.kind, ClauseKind::Order | ClauseKind::Limit)).collect();
        let end = match (ends.first(), ends.last()) {
            (Some(first), Some(last)) => first.head.start..last.body.end,
            _ => 0..0,
        };
        let condition = self.clause(ClauseKind::Where).map(|clause| clause.body.clone());
        if condition.as_ref().is_some_and(|body| outline.is(body.start, "CURRENT") && outline.is(body.start + 1, "OF"))
        {
            return Err("only a cursor knows its row");
        }
        let used = [Some(0..start), condition.clone(), Some(end.clone())];
        let used: Vec<Span> = used.into_iter().flatten().chain(tables.iter().cloned()).collect();
        let functions = self.functions(&used, dialect)?;

        let is_only = head.into_iter().any(|index| outline.is(index, "ONLY"));
        let tables: Vec<String> = tables.iter().map(|span| self.with_lock(span, &target, dialect)).collect();
        let set = self.clause(ClauseKind::Set).map(|clause| clause.body.clone()).unwrap_or_default();
        let is_set = |index: &usize| outline.role(*index) == Role::TargetColumn(self.main);
        Ok(RowsBefore {
            deletes,
            table: target.names.iter().map(|&index| outline.name(index)).collect(),
            columns: set.filter(is_set).map(|index| outline.name(index)).collect(),
            functions,
            dialect,
            with: if start == 0 { String::new() } else { outline.slice(&(0..start)).to_owned() + "\n" },
            top,
            label: outline.str(target.label).to_owned(),
            from: format!("{}{}", if is_only { "ONLY " } else { "" }, tables.join(", ")),
            conditions: condition.iter().map(|body| outline.slice(body).to_owned()).collect(),
            end: outline.slice(&end).to_owned(),
            has_limit,
        })
    }

    /// The table that changes, and what has to stand after `FROM` to find its rows.
    fn tables(&self, written: Span, dialect: Dialect) -> Result<(Target, Vec<Span>), &'static str> {
        let outline = self.outline;
        let from = self.clause(ClauseKind::From).map(|clause| clause.body.clone());
        let within = |span: &Span| -> Vec<&Source> {
            let is_in = |source: &&Source| span.start <= source.span.start && source.span.end <= span.end;
            self.query().sources.iter().filter(is_in).collect()
        };
        let labelled = |span: &Span, name: usize| {
            let name = outline.name(name);
            let is_it = |source: &&Source| outline.label(source).is_some_and(|label| label.eq_ignore_ascii_case(&name));
            within(span).into_iter().find(is_it)
        };
        if written.is_empty() {
            // `DELETE TOP (5) FROM orders`
            let from = from.ok_or("it names no table")?;
            let [source] = within(&from)[..] else { return Err("it names several tables") };
            return Ok((self.target(source)?, vec![from]));
        }
        // `DELETE o.* FROM orders AS o` in MySQL
        let names = written.clone().filter(|index| outline.is_name(*index)).collect::<Vec<_>>();
        let is_name = written.clone().all(|index| outline.is_name(index) || outline.is_any(index, &[".", "*"]));
        let names_from = matches!(dialect, Dialect::Mysql | Dialect::TSql);
        if let Some(from) = from.clone().filter(|_| names_from) {
            if is_name
                && let [name] = names[..]
                && let Some(source) = labelled(&from, name)
            {
                return Ok((self.target(source)?, vec![from]));
            }
            if dialect == Dialect::Mysql {
                return Err("it names several tables");
            }
        }
        let sources = within(&written);
        let target = match &sources[..] {
            [] => return Err("it names no table"),
            [source] => self.target(source)?,
            // `UPDATE orders AS o JOIN customers AS c … SET o.total = 0`
            _ => {
                let set = self.clause(ClauseKind::Set).map(|clause| clause.body.clone()).unwrap_or_default();
                let columns = set.filter(|&index| outline.role(index) == Role::TargetColumn(self.main));
                let owner = |index: usize| (index >= 2 && outline.is(index - 1, ".")).then(|| index - 2);
                let owners = columns.map(owner).collect::<Option<Vec<_>>>().unwrap_or_default();
                let first = *owners.first().ok_or("it does not say which table has the columns")?;
                if owners.iter().any(|&other| !outline.name(other).eq_ignore_ascii_case(&outline.name(first))) {
                    return Err("it changes several tables");
                }
                self.target(labelled(&written, first).ok_or("it does not say which table has the columns")?)?
            }
        };
        Ok((target, [Some(written), from].into_iter().flatten().collect()))
    }

    fn target(&self, source: &Source) -> Result<Target, &'static str> {
        let Origin::Table(names) = &source.origin else { return Err("it writes to a query, and not to a table") };
        let last = *names.last().ok_or("it names no table")?;
        let end = source.alias.map_or(source.span.end, |alias| alias + 1);
        Ok(Target { names: names.clone(), label: source.alias.unwrap_or(last), end })
    }

    /// SQL Server is told next to the table that its rows are going to change.
    fn with_lock(&self, span: &Span, target: &Target, dialect: Dialect) -> String {
        let is_here = span.start < target.end && target.end <= span.end;
        let has_hints = self.outline.is(target.end, "WITH") && self.outline.is(target.end + 1, "(");
        if dialect != Dialect::TSql || !is_here || has_hints {
            return self.outline.slice(span).to_owned();
        }
        let [before, after] = [span.start..target.end, target.end..span.end].map(|part| self.outline.slice(&part));
        format!("{before} WITH (UPDLOCK) {after}").trim_end().to_owned()
    }

    fn functions(&self, used: &[Span], dialect: Dialect) -> Result<BTreeSet<String>, &'static str> {
        let outline = self.outline;
        if used.iter().cloned().flatten().any(|index| outline.is(index, ":=")) {
            return Err("it sets a variable while it looks for the rows");
        }
        // In Oracle, a call needs no parentheses, so any name can be one.
        let is_called =
            |index: &usize| outline.is(index + 1, "(") || dialect == Dialect::Oracle && outline.is_name(*index);
        let calls = used.iter().cloned().flatten().filter(is_called);
        let functions: BTreeSet<String> = calls.map(|index| outline.name(index).to_lowercase()).collect();
        match functions.iter().any(|name| RESTLESS.contains(&name.as_str()) || name.starts_with("pg_advisory")) {
            true => Err("it calls a function that gives another answer each time"),
            false => Ok(functions),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(sql: &str, dialect: Dialect) -> String {
        let rows = RowsBefore::new(sql, dialect).unwrap().unwrap();
        rows.queries(9).join("; ").replace('\n', " ")
    }

    #[test]
    fn an_update_or_delete_tells_which_rows_it_is_about() {
        let postgres = [
            (
                "UPDATE shop.orders SET total = 0, note = 'x' WHERE id = 7;",
                "SELECT orders.* FROM shop.orders WHERE id = 7 LIMIT 9 FOR NO KEY UPDATE OF orders",
            ),
            ("delete from only \"Old\" o -- all", "SELECT o.* FROM ONLY \"Old\" o LIMIT 9 FOR UPDATE OF o"),
            (
                "UPDATE orders AS o SET total = c.total FROM customers c WHERE c.id = o.customer_id RETURNING o.id",
                "SELECT o.* FROM orders AS o, customers c WHERE c.id = o.customer_id LIMIT 9 FOR NO KEY UPDATE OF o",
            ),
            (
                "DELETE FROM orders USING customers c WHERE c.id = customer_id",
                "SELECT orders.* FROM orders, customers c WHERE c.id = customer_id LIMIT 9 FOR UPDATE OF orders",
            ),
            (
                "WITH old AS (SELECT id FROM orders WHERE at < now()) DELETE FROM orders WHERE id IN (SELECT id FROM old)",
                "WITH old AS (SELECT id FROM orders WHERE at < now()) SELECT orders.* FROM orders WHERE id IN (SELECT id FROM old) LIMIT 9 FOR UPDATE OF orders",
            ),
        ];
        let mysql = [
            (
                "DELETE FROM logs WHERE at < NOW() ORDER BY id LIMIT 5",
                "SELECT logs.* FROM logs WHERE at < NOW() ORDER BY id LIMIT 5 FOR UPDATE",
            ),
            (
                "UPDATE orders o JOIN customers c ON c.id = o.customer_id SET o.total = 0, o.note = c.name WHERE c.id = 1",
                "SELECT o.* FROM orders o JOIN customers c ON c.id = o.customer_id WHERE c.id = 1 LIMIT 9 FOR UPDATE",
            ),
            (
                "DELETE o FROM orders o JOIN customers c ON c.id = o.customer_id WHERE c.id = 1",
                "SELECT o.* FROM orders o JOIN customers c ON c.id = o.customer_id WHERE c.id = 1 LIMIT 9 FOR UPDATE",
            ),
        ];
        let sqlite = [("UPDATE OR IGNORE orders SET id = 1", "SELECT orders.* FROM orders LIMIT 9")];
        let mssql = [
            (
                "UPDATE o SET total = 0 FROM dbo.orders AS o JOIN customers c ON c.id = o.customer_id WHERE c.id = 1",
                "SELECT TOP (9) o.* FROM dbo.orders AS o WITH (UPDLOCK) JOIN customers c ON c.id = o.customer_id WHERE c.id = 1",
            ),
            (
                "DELETE TOP (5) FROM [order lines] OUTPUT deleted.id WHERE id > 3",
                "SELECT TOP (5) [order lines].* FROM [order lines] WITH (UPDLOCK) WHERE id > 3",
            ),
            (
                "DELETE orders WHERE id = 3 OPTION (RECOMPILE)",
                "SELECT TOP (9) orders.* FROM orders WITH (UPDLOCK) WHERE id = 3",
            ),
        ];
        let oracle =
            [("UPDATE orders o SET total = 0 WHERE id = 7", "SELECT o.* FROM orders o WHERE id = 7 FOR UPDATE")];
        let all = [
            (Dialect::Oracle, &oracle[..]),
            (Dialect::Postgres, &postgres),
            (Dialect::Mysql, &mysql),
            (Dialect::Sqlite, &sqlite),
            (Dialect::TSql, &mssql),
        ];
        for (dialect, statements) in all {
            for (sql, expected) in statements {
                assert_eq!(query(sql, dialect), *expected, "{sql}");
            }
        }

        let sql = "UPDATE orders AS o SET total = 0, (note, at) = ('x', now()) WHERE lower(name) = 'a'";
        let rows = RowsBefore::new(sql, Dialect::Postgres).unwrap().unwrap();
        assert_eq!(rows.table, ["orders"]);
        assert_eq!(rows.columns.into_iter().collect::<Vec<_>>(), ["at", "note", "total"]);
        assert_eq!(rows.functions.into_iter().collect::<Vec<_>>(), ["lower"]);
    }

    #[test]
    fn a_statement_whose_rows_nobody_can_tell_says_why() {
        let reason = |sql, dialect| RowsBefore::new(sql, dialect).map(|rows| rows.unwrap_err());
        assert_eq!(reason("SELECT 1", Dialect::Postgres), None);
        assert_eq!(reason("EXPLAIN ANALYZE DELETE FROM a", Dialect::Postgres), None);
        assert_eq!(
            reason("DELETE FROM a WHERE random() < 0.5", Dialect::Postgres),
            Some("it calls a function that gives another answer each time")
        );
        assert_eq!(
            reason("WITH moved AS (DELETE FROM a RETURNING *) UPDATE b SET x = 1", Dialect::Postgres),
            Some("another part of it writes too")
        );
        assert_eq!(
            reason("UPDATE a JOIN b USING (id) SET a.x = 1, b.y = 2", Dialect::Mysql),
            Some("it changes several tables")
        );
        assert_eq!(
            reason("UPDATE TOP (5) a SET x = 1", Dialect::TSql),
            Some("it only changes some of the rows that match")
        );
    }

    #[test]
    fn rows_of_several_statements_are_read_together() {
        let read = |sql| RowsBefore::new(sql, Dialect::Sqlite).unwrap().unwrap();
        let mut rows = read("UPDATE t SET a = 1 WHERE id = 1");
        assert!(rows.add(&read("DELETE FROM t WHERE id = 2")));
        assert!(!rows.add(&read("DELETE FROM other WHERE id = 2")));
        assert!(rows.deletes);
        assert_eq!(rows.queries(9), ["SELECT t.*\nFROM t\nWHERE (id = 1)\nOR (id = 2)\nLIMIT 9"]);
    }
}
