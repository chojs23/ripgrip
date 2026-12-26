//! Runs a routine of PostgreSQL step by step.
//!
//! The work is done by `pldbgapi`, an extension of the server. It takes two sessions. One runs the
//! call and stops at every step, and the other one tells it how to go on.
//!
//! A run must be ended with [`Debugger::stop`]. If only the connection of the debugger goes away,
//! the server runs the rest of the routine, and keeps what it changes. If the app ends right
//! before the debugger is there, the session waits for one for ever. It keeps its locks, and only
//! another debugger can end it. So every new run first looks for such sessions.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use ripgrip_sql::routine::{Routine, StepKind};
use tokio::task::JoinHandle;

use crate::{
    DbError, DbObject, Engine, ErrorKind, ObjectKind, Result, ResultSet, Session, Value, Window, catalog::text,
    edit::literal, session::Notices,
};

/// Other sessions can tell by this name that they belong to a debugger.
const NAME: &str = "ripgrip debugger";
/// A user can look at a variable for longer than the server allows a session to do nothing. Not all
/// versions of the server know each of these.
const NO_LIMITS: &str = "SELECT set_config(name, '0', false) FROM pg_settings WHERE name IN
    ('statement_timeout', 'idle_session_timeout', 'idle_in_transaction_session_timeout', 'transaction_timeout')";
/// Rows of the result to keep.
const ROWS: usize = 500;

/// A routine that can be debugged. Lines count from 0 here, and mean those of `ddl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subject {
    pub id: u32,
    pub ddl: String,
    /// It runs only because of a trigger, so nobody can call it.
    pub is_for_trigger: bool,
    /// Where the body starts. The server counts from there.
    first: usize,
    /// The lines where a step starts.
    stops: Vec<usize>,
}

impl Subject {
    fn new(id: u32, ddl: String, is_for_trigger: bool) -> Self {
        let line = |offset: usize| ddl[..offset].matches('\n').count();
        let routine = Routine::new(&ddl, 0..ddl.len(), Engine::Postgres.dialect());
        let (first, mut stops) = routine.map_or((0, Vec::new()), |routine| {
            let steps = routine.all_steps().into_iter().filter(|step| !matches!(step.kind, StepKind::Block { .. }));
            (line(routine.body.start), steps.map(|step| line(step.range.start)).collect())
        });
        stops.sort_unstable();
        stops.dedup();
        Self { id, ddl, is_for_trigger, first, stops }
    }

    /// The first line from here on where the routine can stop.
    pub fn stop_near(&self, line: usize) -> Option<usize> {
        self.stops.iter().copied().find(|stop| *stop >= line)
    }

    /// The line that the server means.
    pub fn line_of(&self, place: Breakpoint) -> usize {
        self.first + place.line.saturating_sub(1)
    }

    pub fn breakpoint(&self, line: usize) -> Breakpoint {
        Breakpoint { routine: self.id, line: (line + 1).saturating_sub(self.first) }
    }
}

/// A line of a routine, counted from 1 by the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Breakpoint {
    pub routine: u32,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct Launch {
    pub routine: u32,
    /// What to run. One of them has to get to the routine.
    pub calls: Vec<String>,
    /// Without any, it stops at the first step.
    pub breakpoints: Vec<Breakpoint>,
    /// Undoes everything that the calls have changed.
    pub rolls_back: bool,
}

/// A routine that has not ended yet, with the place where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// With the types of its arguments.
    pub name: String,
    pub place: Breakpoint,
    /// With their values.
    pub arguments: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub type_name: String,
    pub value: String,
    /// Several blocks can have variables with the same name.
    line: i32,
}

impl Variable {
    /// The value for [`Debugger::set_variable`].
    pub fn sql(&self) -> String {
        let is_plain = self.value == "NULL" || self.value.parse::<f64>().is_ok_and(f64::is_finite);
        if is_plain { self.value.clone() } else { quoted(&self.value) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pause {
    /// The innermost comes first.
    pub frames: Vec<Frame>,
    /// Those of the first frame.
    pub variables: Vec<Variable>,
    /// What the server has said since the last stop.
    pub messages: Vec<String>,
}

#[derive(Debug)]
pub struct Ending {
    /// Of the last call that has one.
    pub result: Result<Option<ResultSet>>,
    pub messages: Vec<String>,
    /// Whether the calls have got to the routine.
    pub is_reached: bool,
}

#[derive(Debug)]
pub enum Progress {
    Paused(Pause),
    Ended(Ending),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Also stops in the routines that the step calls.
    Into,
    Over,
    /// Up to the end of the routine.
    Out,
    /// Up to the next breakpoint.
    Resume,
    /// Up to a line, or to a breakpoint before it.
    To(Breakpoint),
}

pub type Subjects = HashMap<u32, Arc<Subject>>;

/// Finds a routine, and says why it cannot be debugged.
pub async fn subject(session: &mut Session, object: &DbObject) -> Result<Subject> {
    let (Engine::Postgres, ObjectKind::Routine { arguments, .. }) = (session.engine(), &object.kind) else {
        return Err(DbError::query("Only routines of PostgreSQL can be debugged"));
    };
    extension(session).await?;
    let sql = format!(
        "SELECT p.oid::int8, l.lanname, p.prorettype = 'pg_catalog.trigger'::regtype,
                CASE WHEN l.lanname = 'plpgsql' THEN pg_get_functiondef(p.oid) END
         FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace JOIN pg_language l ON l.oid = p.prolang
         WHERE n.nspname = {} AND p.proname = {} AND pg_get_function_identity_arguments(p.oid) = {}",
        quoted(&object.schema),
        quoted(&object.name),
        quoted(arguments)
    );
    let rows = session.rows(&sql).await?;
    let Some(row) = rows.first() else {
        return Err(DbError::query(format!("{} does not exist any more", object.name)));
    };
    if text(row, 1) != "plpgsql" {
        return Err(DbError::query(format!("Only PL/pgSQL can be debugged, and this is {}", text(row, 1))));
    }
    Ok(Subject::new(number(row, 0), text(row, 3), is_true(row, 2)))
}

/// Another routine that a [`Frame`] is in.
async fn subject_of(session: &mut Session, routine: u32) -> Result<Subject> {
    let rows = session.rows(&format!("SELECT pg_get_functiondef({routine})")).await?;
    Ok(Subject::new(routine, rows.first().map(|row| text(row, 0)).unwrap_or_default(), false))
}

/// The schema with the functions of the extension.
async fn extension(session: &mut Session) -> Result<String> {
    let sql = "SELECT quote_ident(n.nspname) FROM pg_extension e JOIN pg_namespace n ON n.oid = e.extnamespace
               WHERE e.extname = 'pldbgapi'";
    if let Some(row) = session.rows(sql).await?.first() {
        return Ok(text(row, 0));
    }
    let sql = "SELECT 1 FROM pg_available_extensions WHERE name = 'pldbgapi'";
    Err(DbError::query(match session.rows(sql).await?.is_empty() {
        true => {
            "The server needs the extension pldbgapi for this. Install the package pldebugger there, and add \
             plugin_debugger to shared_preload_libraries."
        }
        false => "This database needs the extension pldbgapi for this. CREATE EXTENSION pldbgapi adds it.",
    }))
}

pub struct Debugger {
    control: Session,
    /// The schema of the extension.
    schema: String,
    /// How the extension calls this debugger.
    id: String,
    /// Runs the calls, and returns when they are done.
    target: JoinHandle<Result<Option<ResultSet>>>,
    messages: Arc<Notices>,
    breakpoints: HashSet<Breakpoint>,
    subjects: Subjects,
    depth: usize,
    /// The variables are read from this frame.
    selected: usize,
    is_paused: bool,
}

/// The server does not stop its alarm clock when a limit goes away. It only ignores the signal, but
/// pldbgapi takes any signal for an error while it waits. A shorter limit moves the alarm to a time
/// at which nobody waits yet.
async fn take_limits_off(session: &mut Session) -> Result<()> {
    session.rows("SET statement_timeout = 100").await?;
    session.rows(NO_LIMITS).await?;
    session.rows("SELECT pg_sleep(0.15)").await?;
    Ok(())
}

impl Debugger {
    /// Runs the calls up to the first stop. `None` instead of the debugger means that they are done.
    pub async fn start(mut control: Session, mut target: Session, launch: Launch) -> Result<(Option<Self>, Progress)> {
        control.stop_log();
        let schema = extension(&mut control).await?;
        end_forgotten(&mut control, &schema).await?;

        tokio::try_join!(take_limits_off(&mut control), take_limits_off(&mut target))?;
        target.rows(&format!("SET application_name = {}", quoted(NAME))).await?;
        target.rows(&format!("SELECT {schema}.pldbg_oid_debug({})", launch.routine)).await?;
        target.set_manual(launch.rolls_back).await?;
        let messages = target.notices().expect("PostgreSQL has them");
        messages.take();
        let mut target = tokio::spawn(run(target, launch.calls));

        // The target says where it waits for a debugger as soon as it gets to the routine.
        let port = tokio::select! {
            port = messages.find(|message| Some(message.split_once("PLDBGBREAK:")?.1.trim().to_owned())) => port,
            result = &mut target => {
                let ending = Ending { result: ended(result), messages: messages.take(), is_reached: false };
                return Ok((None, Progress::Ended(ending)));
            }
        };
        let id = attach(&mut control, &schema, &port).await?;
        let mut debugger = Self {
            control,
            schema,
            id,
            target,
            messages,
            breakpoints: HashSet::new(),
            subjects: Subjects::new(),
            depth: 0,
            selected: 0,
            is_paused: true,
        };
        match debugger.first_stop(&launch.breakpoints, launch.routine).await {
            Ok(Progress::Paused(pause)) => Ok((Some(debugger), Progress::Paused(pause))),
            Ok(ended) => Ok((None, ended)),
            Err(error) => {
                debugger.stop().await;
                Err(error)
            }
        }
    }

    async fn first_stop(&mut self, breakpoints: &[Breakpoint], routine: u32) -> Result<Progress> {
        for breakpoint in breakpoints {
            self.set_breakpoint(*breakpoint, true).await?;
        }
        // It would stop at every other call of the routine too.
        self.ask("drop_breakpoint", &format!("{routine}, -1")).await?;
        let pause = self.pause().await?;
        let is_there = breakpoints.is_empty() || self.is_at_breakpoint(&pause.frames);
        if is_there { Ok(Progress::Paused(pause)) } else { self.go(Step::Resume).await }
    }

    async fn ask(&mut self, function: &str, arguments: &str) -> Result<Vec<Vec<Value>>> {
        let comma = if arguments.is_empty() { "" } else { ", " };
        let sql = format!("SELECT * FROM {}.pldbg_{function}({}{comma}{arguments})", self.schema, self.id);
        self.control.rows(&sql).await
    }

    /// Goes on until the routine stops again. This must not be dropped before it is done. To end it
    /// early, cancel the statement of the other session.
    pub async fn go(&mut self, step: Step) -> Result<Progress> {
        if let Step::To(place) = step {
            let is_new = !self.breakpoints.contains(&place);
            self.set_breakpoint(place, true).await?;
            let progress = Box::pin(self.go(Step::Resume)).await?;
            if is_new && matches!(progress, Progress::Paused(_)) {
                self.set_breakpoint(place, false).await?;
            }
            return Ok(progress);
        }
        if self.selected != 0 {
            self.look(0).await?;
        }
        let order = match step {
            Step::Into => "step_into",
            Step::Over | Step::Out => "step_over",
            Step::Resume | Step::To(_) => "continue",
        };
        let depth = self.depth;
        loop {
            if let Err(error) = self.ask(order, "").await {
                return self.end(error).await;
            }
            let frames = self.frames().await?;
            // The server also stops in a routine that was left by the last step.
            let is_there = match step {
                Step::Into | Step::Over => true,
                Step::Out => frames.len() < depth || self.is_at_breakpoint(&frames),
                Step::Resume | Step::To(_) => self.is_at_breakpoint(&frames),
            };
            if is_there {
                return Ok(Progress::Paused(self.pause_at(frames).await?));
            }
        }
    }

    fn is_at_breakpoint(&self, frames: &[Frame]) -> bool {
        frames.first().is_some_and(|frame| self.breakpoints.contains(&frame.place))
    }

    /// The server only says that the target is gone, and that is how every run ends.
    async fn end(&mut self, error: DbError) -> Result<Progress> {
        self.is_paused = false;
        if error.kind == ErrorKind::Connection {
            return Err(error);
        }
        let result = ended((&mut self.target).await);
        Ok(Progress::Ended(Ending { result, messages: self.messages.take(), is_reached: true }))
    }

    async fn frames(&mut self) -> Result<Vec<Frame>> {
        let rows = self.ask("get_stack", "").await?;
        let frame = |row: &Vec<Value>| Frame {
            name: text(row, 1),
            place: Breakpoint { routine: number(row, 2), line: number(row, 3) as usize },
            arguments: text(row, 4),
        };
        let frames: Vec<Frame> = rows.iter().map(frame).collect();
        self.depth = frames.len();
        Ok(frames)
    }

    async fn pause(&mut self) -> Result<Pause> {
        let frames = self.frames().await?;
        self.pause_at(frames).await
    }

    async fn pause_at(&mut self, frames: Vec<Frame>) -> Result<Pause> {
        Ok(Pause { frames, variables: self.variables().await?, messages: self.messages.take() })
    }

    async fn variables(&mut self) -> Result<Vec<Variable>> {
        let sql = format!(
            "SELECT name, pg_catalog.format_type(dtype, NULL), value, linenumber FROM {}.pldbg_get_variables({})",
            self.schema, self.id
        );
        let rows = self.control.rows(&sql).await?;
        let variable = |row: &Vec<Value>| Variable {
            name: text(row, 0),
            type_name: text(row, 1),
            value: text(row, 2),
            line: text(row, 3).parse().unwrap_or_default(),
        };
        // Those about the trigger only have a value once the routine has read them.
        let is_unknown = |variable: &Variable| variable.name.starts_with("tg_") && variable.value == "NULL";
        Ok(rows.iter().map(variable).filter(|variable| !is_unknown(variable)).collect())
    }

    /// The variables of a frame.
    pub async fn look(&mut self, frame: usize) -> Result<Vec<Variable>> {
        self.ask("select_frame", &frame.to_string()).await?;
        self.selected = frame;
        self.variables().await
    }

    /// Gives a variable of the frame that was looked at last another value, which is an expression
    /// of SQL. Returns all of them.
    pub async fn set_variable(&mut self, variable: &Variable, value: &str) -> Result<Vec<Variable>> {
        let arguments = format!("{}, {}, {}", quoted(&variable.name), variable.line, quoted(value));
        let rows = self.ask("deposit_value", &arguments).await?;
        if !rows.first().is_some_and(|row| is_true(row, 0)) {
            return Err(DbError::query(format!("{} cannot have this value", variable.name)));
        }
        self.variables().await
    }

    pub async fn set_breakpoint(&mut self, breakpoint: Breakpoint, is_on: bool) -> Result<()> {
        let is_new = if is_on { self.breakpoints.insert(breakpoint) } else { self.breakpoints.remove(&breakpoint) };
        if is_new {
            let order = if is_on { "set_breakpoint" } else { "drop_breakpoint" };
            self.ask(order, &format!("{}, {}", breakpoint.routine, breakpoint.line)).await?;
        }
        Ok(())
    }

    /// The routines that these frames are in, by their numbers.
    pub async fn subjects(&mut self, frames: &[Frame]) -> Result<Subjects> {
        for Frame { place, .. } in frames {
            if !self.subjects.contains_key(&place.routine) {
                let subject = subject_of(&mut self.control, place.routine).await?;
                self.subjects.insert(place.routine, Arc::new(subject));
            }
        }
        Ok(self.subjects.clone())
    }

    /// Ends the run, and undoes what its last statement has done.
    pub async fn stop(mut self) -> Ending {
        if self.is_paused {
            // Without an answer nothing more can be done. The next run tries it again.
            let _ = tokio::time::timeout(PATIENCE, self.ask("abort_target", "")).await;
        }
        let result = match tokio::time::timeout(PATIENCE, &mut self.target).await {
            Ok(result) => ended(result),
            Err(_) => Err(DbError::query("The server does not end the routine")),
        };
        Ending { result, messages: self.messages.take(), is_reached: true }
    }
}

/// How long to wait for the end of a run that was stopped.
const PATIENCE: Duration = Duration::from_secs(3);

async fn run(mut target: Session, calls: Vec<String>) -> Result<Option<ResultSet>> {
    let mut last = None;
    for call in calls {
        let (results, _) = target.query(&call, Window::first(ROWS)).await?;
        last = results.into_iter().last().or(last);
    }
    target.rollback().await?;
    Ok(last)
}

fn ended(result: std::result::Result<Result<Option<ResultSet>>, tokio::task::JoinError>) -> Result<Option<ResultSet>> {
    result.unwrap_or_else(|error| Err(DbError::query(error.to_string())))
}

/// Returns the number that the extension gives to this debugger.
async fn attach(control: &mut Session, schema: &str, port: &str) -> Result<String> {
    // It is a number, also if the message was a forged one.
    let port: u32 = port.parse().map_err(|_| DbError::query("The server has sent a wrong number"))?;
    let rows = control.rows(&format!("SELECT {schema}.pldbg_attach_to_port({port})")).await?;
    let id = rows.first().map(|row| text(row, 0)).unwrap_or_default();
    control.rows(&format!("SELECT * FROM {schema}.pldbg_wait_for_breakpoint({id})")).await?;
    Ok(id)
}

/// Ends the sessions that wait for a debugger which never came. Those that have one do not let
/// another one in, and those of the last seconds can still get theirs.
async fn end_forgotten(control: &mut Session, schema: &str) -> Result<()> {
    let sql = format!(
        "SELECT id FROM pg_stat_get_backend_idset() id JOIN pg_stat_activity a ON a.pid = pg_stat_get_backend_pid(id)
         WHERE a.application_name = {} AND a.usename = current_user AND a.datname = current_database()
           AND a.state = 'active' AND a.query_start < now() - interval '5 seconds'",
        quoted(NAME)
    );
    for row in control.rows(&sql).await? {
        if let Ok(id) = attach(control, schema, &text(&row, 0)).await {
            let _ = control.rows(&format!("SELECT {schema}.pldbg_abort_target({id})")).await;
        }
    }
    Ok(())
}

fn quoted(text: &str) -> String {
    literal(Engine::Postgres, &Value::Text(text.to_owned()))
}

fn number(row: &Vec<Value>, column: usize) -> u32 {
    text(row, column).parse().unwrap_or_default()
}

fn is_true(row: &Vec<Value>, column: usize) -> bool {
    matches!(text(row, column).as_str(), "true" | "t")
}
