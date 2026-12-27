//! Runs joined queries, in a temporary database of SQLite.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use futures_util::future::BoxFuture;

use super::{
    Reach,
    plan::{MAIN, Part, Plan, Rewritten, Rows, plan},
};
use crate::{
    Column, DataSource, DbError, Engine, ErrorKind, Finish, Flow, Result, ResultSet, Session, Sink, Value, Window,
    copy_result::{CopiedRows, ResultCopy},
    edit::{EditTarget, qualified, quote},
};

/// A query that takes more from one table is most likely a mistake. It would keep a server busy and
/// fill the disk here.
const MAX_ROWS: usize = 2_000_000;
/// How many rows tell the types of columns that the server does not know.
const SAMPLE: usize = 100;

pub struct Connection {
    local: Box<Session>,
    reach: Arc<dyn Reach>,
    /// The session of the last query that ran in one data source as a whole, for its next page.
    there: Option<(DataSource, Session)>,
    /// The tables that are here, each with what their rows were asked for.
    loaded: HashMap<String, String>,
    attached: HashSet<String>,
    canceller: Canceller,
    notices: Vec<String>,
}

/// Stops whatever a joined query does at the moment.
#[derive(Clone)]
pub struct Canceller {
    is_stopped: Arc<AtomicBool>,
    running: Arc<Mutex<crate::Canceller>>,
}

impl Canceller {
    pub fn cancel(&self) -> BoxFuture<'_, Result<()>> {
        self.is_stopped.store(true, Ordering::Relaxed);
        let running = self.running.lock().unwrap().clone();
        Box::pin(async move { running.cancel().await })
    }

    pub fn give_up(&self) {
        self.running.lock().unwrap().give_up();
    }
}

impl Connection {
    pub fn open(reach: Arc<dyn Reach>) -> Result<Self> {
        let local = Session::temporary()?;
        let running = Arc::new(Mutex::new(local.canceller()));
        Ok(Self {
            local: Box::new(local),
            reach,
            there: None,
            loaded: HashMap::new(),
            attached: HashSet::new(),
            canceller: Canceller { is_stopped: Arc::default(), running },
            notices: Vec::new(),
        })
    }

    pub fn canceller(&self) -> Canceller {
        self.canceller.clone()
    }

    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// The next query reads its rows again. Otherwise it uses those that are here, as another page of
    /// the same query should.
    pub fn forget_rows(&mut self) -> Result<()> {
        if !self.loaded.is_empty() {
            *self.local = Session::temporary()?;
            self.loaded.clear();
            self.attached.clear();
            self.now_runs_here();
        }
        Ok(())
    }

    /// The sessions of the data sources run their statements in the same way as this one.
    pub fn fetch<'a>(
        &'a mut self,
        sql: &'a str,
        window: Window,
        sink: &'a mut dyn Sink,
    ) -> BoxFuture<'a, Result<Finish>> {
        Box::pin(self.fetch_now(sql, window, sink))
    }

    async fn fetch_now(&mut self, sql: &str, window: Window, sink: &mut dyn Sink) -> Result<Finish> {
        self.canceller.is_stopped.store(false, Ordering::Relaxed);
        let mut sink = Unowned(sink);
        let (parts, query) = match plan(sql, &self.reach.sources())? {
            Plan::There(source, query) => return self.run_there(*source, &query, window, &mut sink).await,
            Plan::Here(parts, query) => (parts, query),
        };
        for part in &parts {
            self.load(part).await?;
        }
        self.local.run(&query.sql, window, &mut sink).await.map_err(|error| query.trace(error))
    }

    async fn run_there(
        &mut self,
        source: DataSource,
        query: &Rewritten,
        window: Window,
        sink: &mut dyn Sink,
    ) -> Result<Finish> {
        let name = source.title();
        let mut session = match self.there.take() {
            Some((known, session)) if known == source => session,
            _ => {
                self.notices.push(format!("Only {name} is needed, so the query runs there"));
                self.connect(&source).await?
            }
        };
        self.now_runs(&session)?;
        let finish = session.run(&query.sql, window, sink).await;
        self.now_runs_here();
        // Another try needs a new connection if this one is lost.
        if !finish.as_ref().is_err_and(|error| error.kind == ErrorKind::Connection) {
            self.there = Some((source, session));
        }
        finish.map_err(|error| about(&name, query.trace(error)))
    }

    async fn connect(&mut self, source: &DataSource) -> Result<Session> {
        let name = source.title();
        let source = DataSource { read_only: true, ..source.clone() };
        self.reach.connect(source).await.map_err(|error| match error.missing_secret() {
            // The app would ask for the password of this data source, which has none.
            Some(_) => DbError::query(format!("{name} needs a password. Connect to it in the explorer first.")),
            None => about(&name, error),
        })
    }

    /// Lets the user stop this session from now on.
    fn now_runs(&self, session: &Session) -> Result<()> {
        *self.canceller.running.lock().unwrap() = session.canceller();
        // This may have come while there was nothing to stop yet.
        if self.canceller.is_stopped.load(Ordering::Relaxed) { Err(cancelled()) } else { Ok(()) }
    }

    fn now_runs_here(&self) {
        *self.canceller.running.lock().unwrap() = self.local.canceller();
    }

    /// Reads the rows of a part, unless they are here.
    async fn load(&mut self, part: &Part) -> Result<()> {
        let table = qualified(Engine::Sqlite, &part.schema, &part.table);
        let wanted = format!("{} {:?}", part.source.id, part.rows);
        if self.loaded.get(&table) == Some(&wanted) {
            return Ok(());
        }
        let schema = part.schema.to_lowercase();
        if part.schema != MAIN && !self.attached.contains(&schema) {
            // A database without a name is a file that SQLite deletes itself.
            let attach = format!("ATTACH DATABASE '' AS {}", quote(Engine::Sqlite, &part.schema));
            self.local.exec(&attach).await.map_err(|error| match error.message.contains("too many attached") {
                true => DbError::query("SQLite joins the tables of at most 10 data sources and schemas"),
                false => error,
            })?;
            self.attached.insert(schema);
        }
        self.local.exec(&format!("DROP TABLE IF EXISTS {table}")).await?;
        let reader = self.connect(&part.source).await?;
        let loaded = match self.now_runs(&reader) {
            Ok(()) => self.receive(part, reader).await,
            Err(error) => Err(error),
        };
        self.now_runs_here();
        loaded?;
        self.loaded.insert(table, wanted);
        Ok(())
    }

    async fn receive(&mut self, part: &Part, mut reader: Session) -> Result<()> {
        let engine = part.source.engine;
        let title = match &part.rows {
            Rows::OfTable { .. } => format!("{}.{}", part.schema, part.table),
            Rows::OfQuery(_) => part.source.title(),
        };
        let (select, sample) = match &part.rows {
            Rows::OfQuery(query) => {
                let sample = sample(&mut reader, &query.sql).await.map_err(|e| about(&title, query.trace(e)))?;
                (query.sql.clone(), sample)
            }
            rows => select(rows, engine, &mut reader).await.map_err(|error| about(&title, error))?,
        };
        let to = EditTarget { engine: Engine::Sqlite, schema: part.schema.clone(), table: part.table.clone() };
        let copy = ResultCopy::into_new(engine, &sample, None, CopiedRows::OfQuery(select), to);
        let copy = copy.map_err(DbError::query)?;

        let (canceller, reach) = (self.canceller.clone(), self.reach.clone());
        let mut has_too_many = false;
        let progress = |rows: usize| {
            reach.loading(&title, rows);
            has_too_many = rows > MAX_ROWS;
            !has_too_many && !canceller.is_stopped.load(Ordering::Relaxed)
        };
        let copied = self.local.copy_result(&copy, Some(reader), progress).await;
        match copied {
            Ok(outcome) => {
                let rows = if outcome.count == 1 { "row" } else { "rows" };
                self.notices.push(format!("{title}: {} {rows} read", outcome.count));
                Ok(())
            }
            Err(_) if has_too_many => Err(DbError::query(format!(
                "{title} has more than {MAX_ROWS} rows for this query. Take fewer of them in a subquery, such as \
                 (SELECT … FROM {title} WHERE …)"
            ))),
            Err(error) if error.kind == ErrorKind::Cancelled => Err(cancelled()),
            Err(error) => Err(about(&title, DbError { position: None, ..error })),
        }
    }
}

/// The query for the rows of a table, with the first ones.
async fn select(rows: &Rows, engine: Engine, reader: &mut Session) -> Result<(String, ResultSet)> {
    let Rows::OfTable { name, columns, filters } = rows else { unreachable!("a query is there already") };
    let head = reader.query(&format!("SELECT * FROM {name}"), Window::first(1)).await?;
    let known = head.0.into_iter().next().unwrap_or_default().columns;
    let is_used =
        |column: &&Column| columns.as_ref().is_none_or(|columns| columns.contains(&column.name.to_lowercase()));
    let mut used: Vec<String> = known.iter().filter(is_used).map(|column| quote(engine, &column.name)).collect();
    // `SELECT count(*)` needs the rows, but none of their columns.
    if used.is_empty() {
        used.extend(known.first().map(|column| quote(engine, &column.name)));
    }
    let select = format!("SELECT {} FROM {name}", used.join(", "));
    let conditions = filters.iter().filter_map(|filter| {
        let column = known.iter().find(|column| filter.is_for(column))?;
        filter.sql(engine, column)
    });
    let conditions: Vec<String> = conditions.collect();
    if !conditions.is_empty() {
        let filtered = format!("{select} WHERE {}", conditions.join(" AND "));
        match sample(reader, &filtered).await {
            // The query checks them as well, so it also works without. An enum of PostgreSQL does
            // not compare to a text that it does not have, for example.
            Err(error) if error.kind == ErrorKind::Query => {}
            sample => return sample.map(|sample| (filtered, sample)),
        }
    }
    let sample = sample(reader, &select).await?;
    Ok((select, sample))
}

async fn sample(reader: &mut Session, sql: &str) -> Result<ResultSet> {
    let (results, _) = reader.query(sql, Window::first(SAMPLE)).await?;
    results.into_iter().next().ok_or_else(|| DbError::query("This returns no rows"))
}

/// Says which data source an error comes from.
fn about(name: &str, error: DbError) -> DbError {
    match error.kind {
        ErrorKind::Cancelled => cancelled(),
        // The session of the user is not the one that is lost, so there is none to open again.
        _ => DbError { kind: ErrorKind::Query, message: format!("{name}: {}", error.message), ..error },
    }
}

fn cancelled() -> DbError {
    DbError::new(ErrorKind::Cancelled, "Cancelled")
}

/// Hides which tables the columns of a result come from. They are not those of this data source, so
/// nothing could be found or changed there.
struct Unowned<'a>(&'a mut dyn Sink);

impl Sink for Unowned<'_> {
    fn begin(&mut self, columns: Vec<Column>) -> Result<()> {
        self.0.begin(columns.into_iter().map(|column| Column { origin: None, ..column }).collect())
    }

    fn row(&mut self, row: Vec<Value>) -> Result<Flow> {
        self.0.row(row)
    }
}
