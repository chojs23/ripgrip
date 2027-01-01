//! Changes a view, a routine, a trigger or the like by the SQL that creates it.

use std::ops::Range;

use ripgrip_sql::{Definition, definition, split, trigger_order, tsql};

use crate::{
    DbError, DbObject, Engine, ObjectKind, OtherKind, Result, Session, Value,
    catalog::text,
    change::{Item, drop, path},
    edit::literal,
    grants::{Securable, Wishes},
    structure::enter,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Redefined {
    /// What the user should know about it, if there is something.
    Done(Option<String>),
    /// Somebody else has changed it meanwhile. This is how it looks now, and nothing was done.
    Outdated(String),
}

/// Whether [`Session::redefine`] can change this. A new table or materialized view would have none of the old rows,
/// and CockroachDB would be without a policy for a moment, in which everybody sees all rows.
pub fn can_redefine(engine: Engine, kind: &ObjectKind) -> bool {
    let has_text = match engine {
        Engine::Postgres
        | Engine::Cockroach
        | Engine::Mysql
        | Engine::SqlServer
        | Engine::Oracle
        | Engine::Sqlite
        | Engine::DuckDb
        | Engine::ClickHouse => true,
        Engine::Redshift | Engine::Redis | Engine::DynamoDb | Engine::MongoDb => false,
    };
    has_text
        && match kind {
            ObjectKind::Table(kind) => *kind == crate::TableKind::View,
            ObjectKind::Routine { .. } => true,
            ObjectKind::Other { kind: OtherKind::Policy, .. } => engine == Engine::Postgres,
            ObjectKind::Other { kind, .. } => {
                matches!(kind, OtherKind::Trigger | OtherKind::Rule | OtherKind::Event | OtherKind::Package)
            }
        }
}

/// The statements of `text` that are not in `known`.
pub fn changed_statements(engine: Engine, known: &str, text: &str) -> Vec<String> {
    let statements = |text: &str| -> Vec<String> {
        split(text, engine.dialect()).into_iter().map(|found| text[found.range].to_owned()).collect()
    };
    let known = statements(known);
    statements(text).into_iter().filter(|sql| !known.contains(sql)).collect()
}

/// A statement for the server, and the part of the text of the user that it was made from.
struct Step {
    sql: String,
    part: Range<usize>,
}

/// The old and the new text of an object.
struct Change<'a> {
    text: &'a str,
    /// These parts of the text are statements. The first one is the definition.
    parts: Vec<Range<usize>>,
    old: Vec<&'a str>,
    definition: Definition,
}

impl<'a> Change<'a> {
    fn new(engine: Engine, object: &DbObject, old: &'a str, text: &'a str) -> Result<Self> {
        let statements = |text: &'a str| -> Vec<Range<usize>> {
            let mut parts: Vec<_> = split(text, engine.dialect()).into_iter().map(|found| found.range).collect();
            // This server also keeps the comments in front.
            if let Some(first) = parts.first_mut().filter(|_| engine == Engine::SqlServer) {
                first.start = text.len() - text.trim_start().len();
            }
            parts
        };
        let expected = keyword(&object.kind);
        let head = |sql: &str| definition(sql, engine.dialect()).filter(|head| head.kind == expected);
        let parts = statements(text);
        let old: Vec<&str> = statements(old).into_iter().map(|part| &old[part]).collect();
        let definition = parts.first().and_then(|part| head(&text[part.clone()]));
        let definition =
            definition.ok_or_else(|| DbError::query(format!("The text has to start with CREATE {expected}")))?;

        let is_same = |a: &str, b: &str| match engine.is_postgres_like() {
            true => a == b,
            false => a.to_lowercase() == b.to_lowercase(),
        };
        // SQL Server keeps the old name in the text of what was renamed.
        let old_name = old.first().and_then(|sql| head(sql)).map(|head| head.own_name);
        let keeps_name = is_same(&definition.own_name, &object.name) || old_name.as_ref() == Some(&definition.own_name);
        let keeps_schema = definition.schema.as_ref().is_none_or(|schema| is_same(schema, &object.schema));
        if !keeps_name || !keeps_schema {
            return Err(DbError::query(format!("The name {} cannot be changed here", object.name)));
        }
        Ok(Self { text, parts, old, definition })
    }

    fn sql(&self, index: usize) -> &'a str {
        &self.text[self.parts[index].clone()]
    }

    fn step(&self, index: usize, sql: String) -> Step {
        Step { sql, part: self.parts[index].clone() }
    }

    /// The definition with another verb.
    fn defined(&self, verb: Option<&str>) -> Step {
        self.step(0, self.definition.rewrite(self.sql(0), verb, None))
    }

    /// Everything behind the definition.
    fn others(&self) -> impl Iterator<Item = Step> + '_ {
        (1..self.parts.len()).map(|index| self.step(index, self.sql(index).to_owned()))
    }

    fn is_new(&self, step: &Step) -> bool {
        !self.old.contains(&&self.text[step.part.clone()])
    }

    /// The new one in place of the old one, and what else has changed.
    fn replaced(&self) -> Vec<Step> {
        std::iter::once(self.defined(Some("CREATE OR REPLACE")))
            .chain(self.others())
            .filter(|step| self.is_new(step))
            .collect()
    }
}

fn keyword(kind: &ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Table(_) => "VIEW",
        ObjectKind::Routine { kind, .. } => kind.keyword(),
        ObjectKind::Other { kind, .. } => kind.keyword(),
    }
}

/// The place in `old` that was at `place` in `new`. It is the same text with something else in one part of it.
fn moved_back(place: usize, new: &str, old: &str) -> Option<usize> {
    let same_start = new.bytes().zip(old.bytes()).take_while(|(new, old)| new == old).count();
    let same_end = new.bytes().rev().zip(old.bytes().rev()).take_while(|(new, old)| new == old).count();
    let from_end = new.len().checked_sub(place)?;
    if place < same_start {
        Some(place)
    } else if from_end <= same_end {
        old.len().checked_sub(from_end)
    } else {
        None
    }
}

impl Session {
    /// Runs the changed `text` of an object that had the definition `known` when the user began. The place of an
    /// error is one in `text`.
    pub async fn redefine(&mut self, object: &DbObject, known: &str, text: &str, overwrite: bool) -> Result<Redefined> {
        let engine = self.engine();
        if !can_redefine(engine, &object.kind) {
            return Err(DbError::query("The definition of this cannot be changed"));
        }
        let now = self.ddl(object).await?;
        if now != known && !overwrite {
            return Ok(Redefined::Outdated(now));
        }
        let change = Change::new(engine, object, &now, text)?;
        let warning = match engine {
            Engine::Postgres => self.redefine_in_postgres(object, &change).await?,
            Engine::Cockroach => self.redefine_in_cockroach(object, &change).await?,
            Engine::Mysql => self.redefine_in_mysql(object, &change).await?,
            Engine::SqlServer => self.redefine_in_mssql(object, &change).await?,
            Engine::DuckDb => self.redefine_in_duckdb(object, &change).await?,
            Engine::ClickHouse => {
                self.run_steps(&change, &change.replaced()).await?;
                None
            }
            Engine::Oracle => {
                // A trigger names its table as from inside of the schema.
                self.exec(&enter(engine, &object.schema).unwrap_or_default()).await?;
                self.run_steps(&change, &change.replaced()).await?;
                None
            }
            _ => self.redefine_in_sqlite(object, &change).await?,
        };
        Ok(Redefined::Done(warning))
    }

    async fn run_steps(&mut self, change: &Change<'_>, steps: &[Step]) -> Result<()> {
        for step in steps {
            if let Err(error) = self.run_each(std::slice::from_ref(&step.sql), false).await {
                let place = |place| moved_back(place, &step.sql, &change.text[step.part.clone()]);
                let position = error.position.and_then(place).map(|place| step.part.start + place);
                return Err(DbError { position, ..error });
            }
        }
        Ok(())
    }

    /// Either all of it, or nothing. `check` can still refuse it at the end.
    async fn run_whole(
        &mut self,
        change: &Change<'_>,
        steps: &[Step],
        check: impl AsyncFnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let [begin, accept, undo] = self.step().await?;
        self.exec(&begin).await?;
        let mut result = self.run_steps(change, steps).await;
        if result.is_ok() {
            result = check(self).await;
        }
        match result {
            Ok(()) => self.accept_step(&accept, &undo).await,
            Err(error) => Err(self.undo_step(&undo, error).await),
        }
    }

    fn dropped(&self, object: &DbObject) -> String {
        drop(self.engine(), &Item::Object(object.clone()), false).unwrap_or_default()
    }

    /// How many routines share this name.
    async fn overloads(&mut self, object: &DbObject) -> Result<String> {
        let quoted = |text: &str| literal(Engine::Postgres, &Value::Text(text.to_owned()));
        let sql = format!(
            "SELECT count(*) FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
             WHERE n.nspname = {} AND p.proname = {}",
            quoted(&object.schema),
            quoted(&object.name)
        );
        Ok(self.rows(&sql).await?.first().map(|row| text(row, 0)).unwrap_or_default())
    }

    async fn redefine_in_postgres(&mut self, object: &DbObject, change: &Change<'_>) -> Result<Option<String>> {
        if matches!(object.kind, ObjectKind::Other { .. }) {
            // Its state and its comment go with the old one, so the text says all about the new one.
            let old = Step { sql: self.dropped(object), part: 0..0 };
            let steps: Vec<Step> = [old, change.defined(None)].into_iter().chain(change.others()).collect();
            self.run_whole(change, &steps, async |_| Ok(())).await?;
            return Ok(None);
        }
        let before = self.overloads(object).await?;
        let check = async |session: &mut Self| match session.overloads(object).await? == before {
            true => Ok(()),
            false => Err(DbError::query(format!("With other parameters, this would be a second {}", object.name))),
        };
        self.run_whole(change, &change.replaced(), check).await?;
        Ok(None)
    }

    /// It commits each of these by itself.
    async fn redefine_in_cockroach(&mut self, object: &DbObject, change: &Change<'_>) -> Result<Option<String>> {
        if matches!(object.kind, ObjectKind::Other { .. }) {
            let steps: Vec<Step> = std::iter::once(change.defined(None)).chain(change.others()).collect();
            self.swap(object, change, &steps, &[]).await?;
            return Ok(None);
        }
        let before = self.overloads(object).await?;
        self.run_steps(change, &change.replaced()).await?;
        let is_another = self.overloads(object).await? != before;
        Ok(is_another.then(|| format!("With other parameters, this has become a second {}", object.name)))
    }

    /// Drops the old one and runs `steps`. If one of them fails, `old` makes the old one again, or its own text if
    /// that is empty.
    async fn swap(&mut self, object: &DbObject, change: &Change<'_>, steps: &[Step], old: &[String]) -> Result<()> {
        let dropped = [self.dropped(object)];
        self.run_each(&dropped, false).await?;
        let Err(error) = self.run_steps(change, steps).await else { return Ok(()) };
        // The definition can be there already if a later statement has failed.
        let _ = self.run_each(&dropped, false).await;
        let own: Vec<String> = change.old.iter().map(|sql| (*sql).to_owned()).collect();
        match self.run_each(if old.is_empty() { &own } else { old }, false).await {
            Ok(()) => Err(error),
            Err(second) => {
                let message = format!("{}\nThe old {} is gone: {}", error.message, object.name, second.message);
                Err(DbError { message, ..error })
            }
        }
    }

    async fn redefine_in_mysql(&mut self, object: &DbObject, change: &Change<'_>) -> Result<Option<String>> {
        let is_mariadb = self.is_mariadb().await?;
        // Its own statements have no schema in their names.
        self.exec(&enter(Engine::Mysql, &object.schema).unwrap_or_default()).await?;
        if matches!(object.kind, ObjectKind::Table(_)) {
            self.run_steps(change, &change.replaced()).await?;
            return Ok(None);
        }

        // Each of these keeps how the server read the text when it was made.
        let name = path(Engine::Mysql, &object.schema, &object.name);
        let created = self.rows(&format!("SHOW CREATE {} {name}", keyword(&object.kind))).await?;
        let quoted = |value: &str| literal(Engine::Mysql, &Value::Text(value.to_owned()));
        let own = self.rows("SELECT @@sql_mode").await?.first().map(|row| text(row, 0)).unwrap_or_default();
        let own = format!("SET SESSION sql_mode = {}", quoted(&own));
        if let Some(row) = created.first() {
            self.exec(&format!("SET SESSION sql_mode = {}", quoted(&text(row, 1)))).await?;
        }

        let result = match &object.kind {
            ObjectKind::Other { kind: OtherKind::Event, .. } => {
                if let Some(row) = created.first() {
                    self.exec(&format!("SET SESSION time_zone = {}", quoted(&text(row, 2)))).await?;
                }
                let steps: Vec<Step> = std::iter::once(change.defined(Some("ALTER"))).chain(change.others()).collect();
                self.run_steps(change, &steps).await.map(|()| None)
            }
            ObjectKind::Other { kind: OtherKind::Package, .. } => {
                self.redefine_package(&name, change).await.map(|()| None)
            }
            ObjectKind::Other { table, .. } => {
                let next = self.next_trigger(object, table).await?;
                let ordered = |sql: &str| ordered(sql, next.as_ref());
                let mut first = change.defined(is_mariadb.then_some("CREATE OR REPLACE"));
                first.sql = ordered(&first.sql);
                let steps: Vec<Step> = std::iter::once(first).chain(change.others()).collect();
                if is_mariadb {
                    self.run_steps(change, &steps).await.map(|()| None)
                } else {
                    let old: Vec<String> = change.old.iter().map(|sql| ordered(sql)).collect();
                    self.swap_checked(object, change, &steps, &old).await.map(|()| None)
                }
            }
            _ if is_mariadb => self.run_steps(change, &change.replaced()).await.map(|()| None),
            _ => {
                let steps: Vec<Step> = std::iter::once(change.defined(None)).chain(change.others()).collect();
                self.swap_with_rights(object, change, &steps, &own).await
            }
        };
        // The app writes its texts for this one.
        self.exec(&own).await?;
        result
    }

    /// A package and its body. The rights on both stay.
    async fn redefine_package(&mut self, name: &str, change: &Change<'_>) -> Result<()> {
        let replaced = |sql: &str| {
            let head = definition(sql, Engine::Mysql.dialect());
            head.map_or_else(|| sql.to_owned(), |head| head.rewrite(sql, Some("CREATE OR REPLACE"), None))
        };
        let all: Vec<Step> =
            (0..change.parts.len()).map(|index| change.step(index, replaced(change.sql(index)))).collect();
        // The server drops the body together with the old package.
        if all.first().is_some_and(|package| change.is_new(package)) {
            let Err(error) = self.run_steps(change, &all).await else { return Ok(()) };
            let old: Vec<String> = change.old.iter().map(|sql| replaced(sql)).collect();
            return Err(match self.run_each(&old, false).await {
                Ok(()) => error,
                Err(second) => {
                    let message = format!("{}\nThe old {name} is gone: {}", error.message, second.message);
                    DbError { message, ..error }
                }
            });
        }
        if all.len() == 1 && change.old.len() > 1 {
            return self.exec(&format!("DROP PACKAGE BODY {name}")).await.map(|_| ());
        }
        let changed: Vec<Step> = all.into_iter().filter(|step| change.is_new(step)).collect();
        self.run_steps(change, &changed).await
    }

    /// The server reads the whole text before it looks whether the name is taken. So a mistake in it shows here, while
    /// the old one is still there.
    async fn swap_checked(
        &mut self,
        object: &DbObject,
        change: &Change<'_>,
        steps: &[Step],
        old: &[String],
    ) -> Result<()> {
        const EXISTS: [&str; 2] = ["[1304]", "[1359]"];
        match self.run_steps(change, &steps[..1]).await {
            // It was dropped just now.
            Ok(()) => return self.run_steps(change, &steps[1..]).await,
            Err(error) if !EXISTS.iter().any(|code| error.message.contains(code)) => return Err(error),
            Err(_) => {}
        }
        self.swap(object, change, steps, old).await
    }

    /// MySQL forgets the rights on a routine when it is dropped.
    async fn swap_with_rights(
        &mut self,
        object: &DbObject,
        change: &Change<'_>,
        steps: &[Step],
        own_mode: &str,
    ) -> Result<Option<String>> {
        let on = Securable::Object(object.clone());
        let before = self.grants(&on).await;
        let result = self.swap_checked(object, change, steps, &[]).await;
        self.exec(own_mode).await?;
        let given = match before {
            Ok(before) => self.give_again(&on, &before.wishes()).await,
            Err(error) => Err(error),
        };
        result?;
        Ok(given.err().map(|error| format!("The permissions on {} could not be kept: {}", object.name, error.message)))
    }

    async fn give_again(&mut self, on: &Securable, wishes: &Wishes) -> Result<()> {
        let missing = self.grants(on).await?.statements(Engine::Mysql, wishes);
        self.run_each(&missing, false).await
    }

    /// The trigger that runs after this one at the same time, and what both wait for.
    async fn next_trigger(&mut self, object: &DbObject, table: &str) -> Result<Option<(String, String)>> {
        let quoted = |value: &str| literal(Engine::Mysql, &Value::Text(value.to_owned()));
        let sql = format!(
            "SELECT n.TRIGGER_NAME, CONCAT(n.ACTION_TIMING, ' ', n.EVENT_MANIPULATION)
             FROM information_schema.TRIGGERS t JOIN information_schema.TRIGGERS n
                 ON n.EVENT_OBJECT_SCHEMA = t.EVENT_OBJECT_SCHEMA AND n.EVENT_OBJECT_TABLE = t.EVENT_OBJECT_TABLE
                 AND n.ACTION_TIMING = t.ACTION_TIMING AND n.EVENT_MANIPULATION = t.EVENT_MANIPULATION
                 AND n.ACTION_ORDER > t.ACTION_ORDER
             WHERE t.TRIGGER_SCHEMA = {} AND t.TRIGGER_NAME = {} AND t.EVENT_OBJECT_TABLE = {}
             ORDER BY n.ACTION_ORDER LIMIT 1",
            quoted(&object.schema),
            quoted(&object.name),
            quoted(table)
        );
        Ok(self.rows(&sql).await?.first().map(|row| (text(row, 0), text(row, 1))))
    }

    async fn redefine_in_mssql(&mut self, object: &DbObject, change: &Change<'_>) -> Result<Option<String>> {
        let engine = Engine::SqlServer;
        let quoted = |text: &str| literal(engine, &Value::Text(text.to_owned()));
        let own = path(engine, &object.schema, &object.name);
        let id = format!("OBJECT_ID({})", quoted(&own));
        // It would take those of this session, which decide what quotes and comparisons with NULL mean.
        let settings =
            format!("SELECT uses_quoted_identifier, uses_ansi_nulls FROM sys.sql_modules WHERE object_id = {id}");
        let settings = self.rows(&settings).await?;
        let is_off = |index: usize| settings.first().is_some_and(|row| text(row, index) != "true");
        let words = [("QUOTED_IDENTIFIER", is_off(0)), ("ANSI_NULLS", is_off(1))];
        let off: Vec<&str> = words.into_iter().filter(|(_, is_off)| *is_off).map(|(word, _)| word).collect();

        let table = match &object.kind {
            ObjectKind::Other { table, .. } => Some(path(engine, &object.schema, table)),
            _ => None,
        };
        let order = format!(
            "SELECT type_desc, CASE WHEN is_first = 1 THEN 'First' ELSE 'Last' END FROM sys.trigger_events
             WHERE object_id = {id} AND (is_first = 1 OR is_last = 1)"
        );
        let order = if table.is_some() { self.rows(&order).await? } else { Vec::new() };

        // A name without a schema means the own one of this user, and after a renaming it is an old one.
        let here = self.rows("SELECT SCHEMA_NAME()").await?.first().map(|row| text(row, 0)).unwrap_or_default();
        let is_right = change.definition.own_name.to_lowercase() == object.name.to_lowercase()
            && (change.definition.schema.is_some() || here == object.schema);
        let named = if is_right { change.sql(0).to_owned() } else { tsql::with_name(change.sql(0), &own, None) };
        let first = change.step(0, tsql::as_alter(&named));
        let is_changed = change.is_new(&first);
        // The indexes of a view go when it changes.
        let more = change.others().filter(|step| change.is_new(step) || is_changed && tsql::is_index(&step.sql));
        let mut steps: Vec<Step> = is_changed.then_some(first).into_iter().chain(more).collect();
        if let Some(table) = &table {
            let disables = |sql: &str| sql.trim_start().to_ascii_uppercase().starts_with("DISABLE TRIGGER");
            let was_disabled = change.old.iter().any(|sql| disables(sql));
            if was_disabled && !(0..change.parts.len()).any(|index| disables(change.sql(index))) {
                steps.push(Step { sql: format!("ENABLE TRIGGER {own} ON {table}"), part: 0..0 });
            }
        }

        for word in &off {
            self.exec(&format!("SET {word} OFF")).await?;
        }
        let check = async |session: &mut Self| {
            for row in &order {
                let (event, place) = (text(row, 0), text(row, 1));
                let still = format!(
                    "SELECT 1 FROM sys.trigger_events WHERE object_id = {id} AND type_desc = {}",
                    quoted(&event)
                );
                if !session.rows(&still).await?.is_empty() {
                    let [own, place, event] = [&own, &place, &event].map(|text| quoted(text));
                    session.exec(&format!("EXEC sp_settriggerorder {own}, {place}, {event}")).await?;
                }
            }
            Ok(())
        };
        let result = self.run_whole(change, &steps, check).await;
        for word in &off {
            self.exec(&format!("SET {word} ON")).await?;
        }
        result.map(|()| None)
    }

    /// The comment goes with the old one, and a new one in its place does not take it over.
    async fn redefine_in_duckdb(&mut self, object: &DbObject, change: &Change<'_>) -> Result<Option<String>> {
        let old = Step { sql: self.dropped(object), part: 0..0 };
        let steps: Vec<Step> = [old, change.defined(Some("CREATE"))].into_iter().chain(change.others()).collect();
        self.run_whole(change, &steps, async |_| Ok(())).await?;
        Ok(None)
    }

    async fn redefine_in_sqlite(&mut self, object: &DbObject, change: &Change<'_>) -> Result<Option<String>> {
        // The triggers of a view go with it. None of them names the file that it is in.
        let placed = |index: usize| {
            let sql = change.sql(index);
            let head = definition(sql, Engine::Sqlite.dialect()).filter(|head| head.schema.is_none());
            let name = head.as_ref().map(|head| path(Engine::Sqlite, &object.schema, &head.own_name));
            change.step(index, head.map_or_else(|| sql.to_owned(), |head| head.rewrite(sql, None, name.as_deref())))
        };
        let old = Step { sql: self.dropped(object), part: 0..0 };
        let steps: Vec<Step> = std::iter::once(old).chain((0..change.parts.len()).map(placed)).collect();
        self.run_whole(change, &steps, async |_| Ok(())).await?;
        Ok(None)
    }
}

/// A new trigger would run after all others that wait for the same.
fn ordered(sql: &str, next: Option<&(String, String)>) -> String {
    let mut sql = sql.to_owned();
    if let Some((next, waits_for)) = next
        && let Some(head) = definition(&sql, Engine::Mysql.dialect())
        && let Some((now, end)) = trigger_order(&sql, &head.name)
        && now == *waits_for
    {
        sql.insert_str(end, &format!(" PRECEDES {}", crate::complete::identifier(Engine::Mysql, next)));
    }
    sql
}
