//! Asks a server what the values of a column are like.

use super::Session;
use crate::{
    Collector, DbError, Engine, Result, ResultSet, Value, ValueKind, Window,
    edit::{collection_path, first_rows, push_clauses, qualified, quote},
    oracle, shell,
    summary::{Details, MOST_ROWS, MOST_VALUES, Steps, Subject, Summary, is_text, short_average},
    value::is_plain_number,
};

/// What becomes of the values as `v`, in the words of an engine.
struct Questions<'a> {
    engine: Engine,
    subject: &'a Subject,
}

impl Session {
    /// Reads the column up to three times, but nothing else of the table.
    pub async fn summarize(&mut self, subject: &Subject) -> Result<Summary> {
        if !self.engine.can_sort() {
            return Err(DbError::query(format!("{} cannot do this", self.engine.label())));
        }
        if self.engine == Engine::Oracle && !oracle::can_be_compared(&subject.column.type_name) {
            return Err(DbError::query(format!("{} cannot do this", self.engine.label())));
        }
        let questions = Questions { engine: self.engine, subject };
        let numbers = self.answer(&questions.numbers()).await?;
        // An empty collection of MongoDB has no answer.
        let Some(row) = numbers.rows.first() else { return Ok(Summary::default()) };
        let number = |column: usize| count(&row[column]);
        let rows = number(0);
        let mut summary = Summary {
            rows,
            nulls: rows - number(1).min(rows),
            different: number(2),
            details: questions.details(&numbers, row),
            is_part: !subject.reads_all && rows >= MOST_ROWS,
            ..Summary::default()
        };
        if self.engine == Engine::MongoDb {
            let different = self.answer(&questions.different()).await?;
            summary.different = different.rows.first().map_or(0, |row| count(&row[0]));
        }
        if summary.has_repeated() {
            let top = self.answer(&questions.top()).await?;
            let pair = |row: Vec<Value>| <[Value; 2]>::try_from(row).ok().map(|[value, rows]| (value, count(&rows)));
            summary.top = top.rows.into_iter().filter_map(pair).collect();
        }
        if let Some(steps) = summary.steps() {
            let found = self.answer(&questions.spread(&steps)).await?;
            let mut counts = Vec::new();
            for row in &found.rows {
                let position = count(&row[0]) as usize;
                counts.resize(counts.len().max(position + 1), 0);
                counts[position] = count(&row[1]);
            }
            summary.bars = steps.bars(&counts);
        }
        Ok(summary)
    }

    async fn answer(&mut self, question: &str) -> Result<ResultSet> {
        let mut collector = Collector::new(Window::ALL);
        self.fetch(question, Window::ALL, &mut collector, false).await?;
        Ok(collector.results.pop().unwrap_or_default())
    }
}

fn count(value: &Value) -> u64 {
    value.display().and_then(|text| text.parse().ok()).unwrap_or_default()
}

impl Questions<'_> {
    /// One row: how many rows and values there are, how many different ones, the smallest, the largest, the
    /// average, the lengths of the shortest and the longest text, and how many texts are empty.
    fn numbers(&self) -> String {
        if self.engine == Engine::MongoDb {
            let length = "{$cond: [{$eq: [{$type: \"$v\"}, \"string\"]}, {$strLenCP: \"$v\"}, null]}";
            // Its order puts NULL and what is missing before everything else.
            return self.stages(&format!(
                "{{$group: {{_id: null, rows: {{$sum: 1}}, values: {{$sum: {{$cond: [{{$gt: [\"$v\", null]}}, 1, 0]}}}}, \
                 different: {{$sum: 0}}, min: {{$min: \"$v\"}}, max: {{$max: \"$v\"}}, average: {{$avg: \"$v\"}}, \
                 shortest: {{$min: {length}}}, longest: {{$max: {length}}}, \
                 empty: {{$sum: {{$cond: [{{$eq: [\"$v\", \"\"]}}, 1, 0]}}}}}}}}, {{$project: {{_id: 0}}}}"
            ));
        }
        let column = &self.subject.column;
        let has_types = self.engine != Engine::Sqlite;
        let has_order = !has_types || matches!(column.kind, ValueKind::Number | ValueKind::DateTime);
        let average = match self.engine {
            Engine::Sqlite => "AVG(CASE WHEN typeof(v) IN ('integer', 'real') THEN v END)",
            // PostgreSQL uses these numbers as names.
            _ if column.kind != ValueKind::Number || column.type_name == "oid" => "NULL",
            // The average of whole numbers would be a whole number.
            Engine::SqlServer => "AVG(CAST(v AS float))",
            _ => "AVG(v)",
        };
        let length = match self.engine {
            _ if has_types && !is_text(column) => None,
            Engine::Mysql => Some("CHAR_LENGTH(v)"),
            Engine::SqlServer => Some("LEN(v)"),
            Engine::Oracle if self.is_cut() => Some("l"),
            _ => Some("LENGTH(v)"),
        };
        let count = self.count();
        let [min, max] = ["MIN", "MAX"].map(|name| if has_order { format!("{name}(v)") } else { "NULL".into() });
        let lengths = length.map_or("NULL, NULL, NULL".into(), |length| {
            format!("MIN({length}), MAX({length}), {count}(CASE WHEN v = '' THEN 1 END)")
        });
        format!(
            "SELECT {count}(*), {count}(v), {count}(DISTINCT v), {min}, {max}, {average}, {lengths}\nFROM ({}) r",
            self.rows()
        )
    }

    fn details(&self, answer: &ResultSet, row: &[Value]) -> Details {
        let column = &self.subject.column;
        let (min, max) = (row[3].clone(), row[4].clone());
        let texts = Details::Texts { shortest: count(&row[6]), longest: count(&row[7]), empty: count(&row[8]) };
        match (&min, &max) {
            (Value::Number(low), Value::Number(high)) => {
                let average = row[5].display().filter(|text| is_plain_number(text)).map(|text| short_average(&text));
                let has_all = [low, high].iter().all(|text| is_plain_number(text));
                Details::Numbers { min, max, average: average.filter(|_| has_all) }
            }
            (Value::Text(low), Value::Text(high)) => {
                let is_time = match self.engine {
                    // The types belong to the values.
                    Engine::MongoDb => [3, 4].iter().all(|index| answer.columns[*index].type_name == "date"),
                    // There is no type for dates.
                    Engine::Sqlite => [low, high].iter().all(|text| crate::chart::time::parse(text).is_some()),
                    _ => true,
                };
                match self.engine {
                    _ if is_time => Details::Times { min, max },
                    // All the values between two texts are texts. Those with another type are not in here.
                    Engine::MongoDb if answer.columns[3].type_name == "string" => texts,
                    Engine::Sqlite if is_text(column) => texts,
                    _ => Details::Other,
                }
            }
            // It was not asked for the smallest one.
            _ if row[6] != Value::Null && row[3] == Value::Null => texts,
            _ => Details::Other,
        }
    }

    fn different(&self) -> String {
        self.stages("{$match: {$expr: {$gt: [\"$v\", null]}}}, {$group: {_id: \"$v\"}}, {$count: \"n\"}")
    }

    /// The values that come up most, and in how many rows.
    fn top(&self) -> String {
        if self.engine == Engine::MongoDb {
            return self.stages(&format!(
                "{{$match: {{$expr: {{$gt: [\"$v\", null]}}}}}}, {{$group: {{_id: \"$v\", n: {{$sum: 1}}}}}}, \
                 {{$sort: {{n: -1, _id: 1}}}}, {{$limit: {MOST_VALUES}}}"
            ));
        }
        let rest = format!("FROM ({}) r\nWHERE v IS NOT NULL GROUP BY v ORDER BY n DESC, v", self.rows());
        let count = self.count();
        match self.engine {
            Engine::SqlServer => format!("SELECT TOP {MOST_VALUES} v, {count}(*) AS n\n{rest}"),
            _ => format!("SELECT v, {count}(*) AS n\n{rest} {}", first_rows(self.engine, MOST_VALUES)),
        }
    }

    /// How many rows there are for each position. Those without any are not in there.
    fn spread(&self, steps: &Steps) -> String {
        // The labels are in the time of the values, not in that of Greenwich.
        let value = match (self.engine, self.subject.column.type_name.as_str()) {
            (Engine::SqlServer, name) if name.starts_with("datetimeoffset") => "CAST(v AS datetime2)",
            (Engine::Oracle, name) if name.ends_with("TIME ZONE") => "CAST(v AS TIMESTAMP)",
            _ => "v",
        };
        if self.engine == Engine::MongoDb {
            return self.stages(&format!(
                "{{$match: {{$expr: {{$gt: [\"$v\", null]}}}}}}, {{$group: {{_id: {}, n: {{$sum: 1}}}}}}",
                steps.switch("\"$v\"")
            ));
        }
        format!(
            "SELECT p, {}(*)\nFROM (SELECT {} AS p\nFROM ({}) r\nWHERE v IS NOT NULL) s\nGROUP BY p",
            self.count(),
            steps.case(self.engine, value),
            self.rows()
        )
    }

    fn count(&self) -> &'static str {
        // The other one of SQL Server ends at two billion rows.
        if self.engine == Engine::SqlServer { "COUNT_BIG" } else { "COUNT" }
    }

    /// The query with the column as `v`.
    fn rows(&self) -> String {
        let Subject { schema, table, filter, reads_all, .. } = self.subject;
        let is_top = self.engine == Engine::SqlServer && !reads_all;
        let top = if is_top { format!("TOP {MOST_ROWS} ") } else { String::new() };
        let length = match self.is_cut() {
            true => format!(", LENGTH({}) AS l", quote(self.engine, &self.subject.column.name)),
            false => String::new(),
        };
        let table = qualified(self.engine, schema, table);
        let mut sql = format!("SELECT {top}{} AS v{length} FROM {table}", self.value());
        push_clauses(&mut sql, filter, "");
        if !is_top && !reads_all {
            sql += &format!("\n{}", first_rows(self.engine, MOST_ROWS as usize));
        }
        // The filter can end with a comment.
        sql + "\n"
    }

    /// Oracle does not compare long texts. Nearly all that differ do so at their start.
    fn is_cut(&self) -> bool {
        self.engine == Engine::Oracle && matches!(self.subject.column.type_name.as_str(), "CLOB" | "NCLOB")
    }

    /// The column as something that can be compared.
    fn value(&self) -> String {
        let column = &self.subject.column;
        let name = quote(self.engine, &column.name);
        let as_type = |type_name: &str| format!("CAST({name} AS {type_name})");
        let is_loose = matches!(column.kind, ValueKind::Json | ValueKind::Enum | ValueKind::Other);
        match self.engine {
            Engine::Redshift if column.type_name == "super" => format!("JSON_SERIALIZE({name})"),
            Engine::Postgres | Engine::Cockroach | Engine::Redshift if is_loose => as_type("text"),
            // A text with a collation has no functions there.
            Engine::Cockroach if column.kind == ValueKind::Text => as_type("text"),
            Engine::Mysql if is_loose => as_type("char"),
            Engine::Oracle => {
                // A text takes 4,000 bytes there.
                let start = |sql: &str| format!("DBMS_LOB.SUBSTR({sql}, 1000, 1)");
                match column.type_name.as_str() {
                    "BLOB" => format!("RAWTOHEX({})", start(&name)),
                    "CLOB" | "NCLOB" => start(&name),
                    "JSON" | "XMLTYPE" => start(&oracle::shown_text(&name, &column.type_name)),
                    _ => name,
                }
            }
            Engine::SqlServer => match (column.kind, column.type_name.as_str()) {
                (_, "uniqueidentifier" | "sql_variant") => name,
                (ValueKind::Binary, _) => as_type("varbinary(max)"),
                (ValueKind::Text, "text" | "ntext") | (ValueKind::Json | ValueKind::Other, _) => {
                    as_type("nvarchar(max)")
                }
                _ => name,
            },
            _ => name,
        }
    }

    /// A pipeline that starts with the values as `v`.
    fn stages(&self, stages: &str) -> String {
        let Subject { schema, table, column, filter, reads_all } = self.subject;
        let name = crate::document::Node::String(column.name.clone()).to_shell();
        let field = match column.name.contains(['.', '$']) {
            // Otherwise, it would be a path to a field of a field.
            true => format!("{{$getField: {{$literal: {name}}}}}"),
            false => crate::document::Node::String(format!("${}", column.name)).to_shell(),
        };
        let limit = if *reads_all { String::new() } else { format!("{{$limit: {MOST_ROWS}}}, ") };
        format!(
            "{}.aggregate([{{$match: {}}}, {limit}{{$project: {{_id: 0, v: {field}}}}}, {stages}])",
            collection_path(schema, table),
            Some(shell::document(filter)).filter(|filter| !filter.is_empty()).unwrap_or("{}".into())
        )
    }
}
