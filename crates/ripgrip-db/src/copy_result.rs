//! Copies the rows of a result into a table, which can be in another database.

use std::{borrow::Cow, sync::Arc};

use jiff::{civil::DateTime, tz::TimeZone};

use crate::{
    Catalog, Column, ColumnInfo, Engine, Outcome, Result, ResultSet, Session, Table, Value, ValueKind,
    copy::{Family, Fit, convert, insert_into, match_names, needs_utc, size, stopped, target, warnings},
    design::{Design, DesignedColumn},
    edit::EditTarget,
    import::batch,
    rounding,
};

/// MySQL has the shortest names: 64 letters. In PostgreSQL there can be 63 bytes. SQLite has no limit.
const NAME_BYTES: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopiedRows {
    /// All that the query returns when it runs again.
    OfQuery(String),
    Loaded(Arc<ResultSet>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultCopy {
    pub rows: CopiedRows,
    pub to: EditTarget,
    /// Makes the new table. Empty if the rows go into one that is there.
    pub create: Vec<String>,
    from: Engine,
    /// For each column of the result the one of the table that gets its values.
    columns: Vec<Option<ColumnInfo>>,
    /// The places of those whose values are times that MySQL has to return, or to take, in UTC.
    in_utc: Vec<usize>,
}

impl ResultCopy {
    /// Copies into a new table. `catalog` is what is known about the database of the result. It
    /// tells more about the columns than the result does, such as the length of a text.
    pub fn into_new(
        from: Engine,
        result: &ResultSet,
        catalog: Option<&Catalog>,
        rows: CopiedRows,
        to: EditTarget,
    ) -> Result<Self, String> {
        let names = names(&result.columns, to.engine);
        let infos = names.into_iter().enumerate().map(|(index, name)| {
            let type_name = type_name(from, to.engine, result, index, catalog);
            ColumnInfo { name, type_name, ..ColumnInfo::default() }
        });
        let infos: Vec<ColumnInfo> = infos.collect();
        let design = Design {
            schema: to.schema.clone(),
            name: to.table.clone(),
            columns: infos.iter().map(|info| DesignedColumn { origin: None, info: info.clone() }).collect(),
            ..Design::default()
        };
        let create = design.create(to.engine)?;
        let columns: Vec<_> = infos.into_iter().map(Some).collect();
        Ok(Self { in_utc: in_utc(from, result, to.engine, &columns), columns, rows, to, create, from })
    }

    /// Adds the rows to a table that is there. Columns with the same name belong together.
    pub fn into_existing(
        from: Engine,
        result: &ResultSet,
        rows: CopiedRows,
        to: EditTarget,
        existing: &Table,
    ) -> Result<Self, String> {
        let free: Vec<&ColumnInfo> = existing.columns.iter().filter(|column| !column.generated).collect();
        let names: Vec<&str> = result.columns.iter().map(|column| column.name.as_str()).collect();
        let others: Vec<&str> = free.iter().map(|column| column.name.as_str()).collect();
        let found = match_names(&names, &others, false).into_iter();
        let columns: Vec<_> = found.map(|place| place.map(|place| free[place].clone())).collect();
        if columns.iter().all(Option::is_none) {
            return Err(format!("No column of {} has the name of one in the result", to.table));
        }
        Ok(Self { in_utc: in_utc(from, result, to.engine, &columns), columns, rows, to, create: Vec::new(), from })
    }

    /// The names of the columns that get values.
    pub fn filled(&self) -> Vec<&str> {
        self.columns.iter().flatten().map(|info| info.name.as_str()).collect()
    }

    /// The query with only those columns that go into the table.
    fn select(&self, sql: &str) -> String {
        if self.columns.iter().all(Option::is_some) {
            return sql.to_owned();
        }
        // Two columns of a result can have the same name, so they get new ones here.
        let all: Vec<String> = (1..=self.columns.len()).map(|number| format!("c{number}")).collect();
        let used = all.iter().zip(&self.columns).filter(|(_, info)| info.is_some()).map(|(name, _)| name.as_str());
        let used: Vec<&str> = used.collect();
        if self.to.engine == Engine::SqlServer {
            return ripgrip_sql::tsql::select_from(sql, &all, &used);
        }
        // The query can end with a comment.
        format!("WITH copied ({}) AS (\n{sql}\n) SELECT {} FROM copied", all.join(", "), used.join(", "))
    }
}

fn in_utc(from: Engine, result: &ResultSet, to: Engine, columns: &[Option<ColumnInfo>]) -> Vec<usize> {
    let pairs = result.columns.iter().zip(columns).enumerate();
    let is_wanted = |old: &Column, new: &ColumnInfo| needs_utc((from, &old.type_name), (to, &new.type_name));
    pairs.filter_map(|(place, (old, new))| is_wanted(old, new.as_ref()?).then_some(place)).collect()
}

/// A time that is written in this zone, in UTC.
fn moved_to_utc(value: &mut Value, zone: &TimeZone) {
    let Value::Text(text) = value else { return };
    let moment = text.parse::<DateTime>().and_then(|time| time.to_zoned_datetime(zone.clone()));
    if let Ok(moment) = moment {
        *text = moment.with_time_zone(TimeZone::UTC).strftime("%Y-%m-%d %H:%M:%S%.f").to_string();
    }
}

/// Names that are different from each other, and not too long.
fn names(columns: &[Column], engine: Engine) -> Vec<String> {
    let longest = if engine == Engine::Sqlite { usize::MAX } else { NAME_BYTES };
    let mut names: Vec<String> = Vec::new();
    for (index, column) in columns.iter().enumerate() {
        let name = column.name.trim();
        let name = &name[..name.floor_char_boundary(longest)];
        let name = if name.is_empty() { format!("column{}", index + 1) } else { name.to_owned() };
        let is_taken = |name: &str| names.iter().any(|other| other.eq_ignore_ascii_case(name));
        let mut numbered = (2..).map(|number| format!("{name}_{number}"));
        let free = if is_taken(&name) { numbered.find(|name| !is_taken(name)) } else { None };
        names.push(free.unwrap_or(name));
    }
    names
}

/// The type of a table column that takes the values of this one, in the same database.
pub(crate) fn type_of(engine: Engine, column: &Column) -> String {
    // SQLite takes any value without a type, and does not tell that of a calculated one.
    if engine == Engine::Sqlite {
        return column.type_name.clone();
    }
    let result = ResultSet { columns: vec![column.clone()], ..ResultSet::default() };
    type_name(engine, engine, &result, 0, None)
}

fn type_name(from: Engine, to: Engine, result: &ResultSet, index: usize, catalog: Option<&Catalog>) -> String {
    let column = &result.columns[index];
    let known = column.origin.as_ref().and_then(|origin| {
        let table = catalog?.schema(&origin.schema)?.tables.iter().find(|table| table.name == origin.table)?;
        table.columns.iter().find(|info| info.name == origin.column)
    });
    if let Some(info) = known {
        return convert(from, to, info, false, false).type_name;
    }
    // What it tells is always the type of a column too, such as that of a list.
    if from == Engine::DuckDb && to == from {
        return column.type_name.clone();
    }
    // MySQL leaves out what its types need, such as the length of a text. PostgreSQL does not need it.
    // In Redshift, though, it has only 256 bytes then.
    if from.is_postgres_like() && to.is_postgres_like() && (from == to || to != Engine::Redshift) {
        // Without a length, there is only one.
        return if column.type_name == "bit" { "varbit".into() } else { column.type_name.clone() };
    }
    let family = match family(from, column, result.rows.iter().map(|row| &row[index])) {
        // MySQL does not tell the length, and a `bpchar` of PostgreSQL can be without one.
        Family::Char(_) if !column.type_name.contains('(') => Family::Text,
        family => family,
    };
    family.name(to, false)
}

/// What a calculated column holds. Some databases do not tell, and then the loaded rows do.
pub(crate) fn family<'a>(engine: Engine, column: &Column, values: impl Iterator<Item = &'a Value> + Clone) -> Family {
    if engine.is_relational() && !column.type_name.is_empty() {
        // Results of PostgreSQL call every `char` that. In a table, it is one that has no limit.
        let type_name = if column.type_name == "bpchar" { "character" } else { &column.type_name };
        let family = Family::of(engine, type_name);
        return match family {
            Family::Text if column.kind == ValueKind::Binary => Family::Bytes,
            family => family,
        };
    }
    let mut known = values.filter(|value| **value != Value::Null).peekable();
    if known.peek().is_none() {
        return Family::Text;
    }
    let is_whole = |value: &Value| matches!(value, Value::Number(text) if text.parse::<i64>().is_ok());
    match column.kind {
        ValueKind::Bool => Family::Bool,
        ValueKind::Json => Family::Json,
        _ if known.clone().all(is_whole) => Family::Integer(8),
        _ if known.clone().all(|value| matches!(value, Value::Number(_))) => match engine {
            Engine::Sqlite => Family::Double,
            _ => Family::Decimal(None),
        },
        _ if known.all(|value| matches!(value, Value::Bytes(_))) => Family::Bytes,
        _ => Family::Text,
    }
}

impl Session {
    /// Copies the rows of a result into this database: either everything, or nothing.
    ///
    /// `reader` is connected to the database of the result. There is none if that is this one, or
    /// if nothing has to be read there.
    pub async fn copy_result(
        &mut self,
        copy: &ResultCopy,
        reader: Option<Session>,
        mut progress: impl FnMut(usize) -> bool,
    ) -> Result<Outcome> {
        self.keep_values().await?;
        let fill = async |session: &mut Session| session.fill_from_result(copy, reader, &mut progress).await;
        self.make_and_fill(&copy.create, &target(&copy.to), fill).await
    }

    async fn fill_from_result(
        &mut self,
        copy: &ResultCopy,
        reader: Option<Session>,
        progress: &mut impl FnMut(usize) -> bool,
    ) -> Result<Outcome> {
        let head = insert_into(&copy.to, &copy.filled());
        self.take_numbers(&target(&copy.to), &copy.filled(), true).await?;
        let fit = |info: &ColumnInfo| Fit::new(copy.from, copy.to.engine, info);
        let fits: Vec<Option<Fit>> = copy.columns.iter().map(|info| info.as_ref().map(fit)).collect();
        let (count, rounded) = match (&copy.rows, reader) {
            (CopiedRows::OfQuery(sql), None) => (self.insert_query(&head, &copy.select(sql)).await?, 0),
            (CopiedRows::OfQuery(sql), Some(mut reader)) => {
                match copy.in_utc.is_empty() {
                    true => reader.use_time_zone_of(self).await?,
                    false => self.use_utc_with(&mut reader).await?,
                }
                self.receive_rows(sql.clone(), &head, &fits, reader, progress).await?
            }
            (CopiedRows::Loaded(result), reader) => {
                let mut rows = Cow::Borrowed(&result.rows);
                // The times are already written in the zone of the other session.
                if let Some(mut reader) = reader {
                    reader.check_zone_of_loaded_rows().await?;
                    self.use_time_zone_of(&mut reader).await?;
                    if !copy.in_utc.is_empty() && copy.from == Engine::Mysql {
                        let zone = reader.own_time_zone().await?;
                        for row in rows.to_mut() {
                            copy.in_utc.iter().for_each(|&place| moved_to_utc(&mut row[place], &zone));
                        }
                    }
                    if !copy.in_utc.is_empty() {
                        self.use_utc_with(&mut reader).await?;
                    }
                }
                self.insert_loaded(&head, &fits, &rows, progress).await?
            }
        };
        let taken = self.pass_numbers(&target(&copy.to), &copy.filled()).await?;
        Ok(Outcome { count, warning: warnings([rounding::warning(rounded), taken]) })
    }

    async fn insert_loaded(
        &mut self,
        head: &str,
        fits: &[Option<Fit>],
        rows: &[Vec<Value>],
        progress: &mut impl FnMut(usize) -> bool,
    ) -> Result<(usize, usize)> {
        let (mut done, mut rounded) = (0, 0);
        let (most_rows, most_bytes) = batch(self.engine());
        while done < rows.len() {
            let mut bytes = 0;
            let fitting = rows[done..].iter().take(most_rows).take_while(|row| {
                let has_room = bytes < most_bytes;
                bytes += size(row);
                has_room
            });
            let end = done + fitting.count();
            rounded += self.insert_rows(head, fits, &rows[done..end]).await?;
            done = end;
            if !progress(done) {
                return Err(stopped());
            }
        }
        Ok((done, rounded))
    }
}
