//! Runs routines of PostgreSQL step by step.
//!
//! The tests need the server `debugger` of `compose.yaml`.

use std::time::Duration;

use ripgrip_db::{
    Credentials, DataSource, DbObject, Engine, ObjectKind, RoutineKind, Session, Tunnels, Value, Window,
    debugger::{Debugger, Ending, Launch, Pause, Progress, Step, Subject, subject},
};

const ROUTINES: &str = "
CREATE TABLE visits (id int, total int);
CREATE FUNCTION twice(x int) RETURNS int LANGUAGE plpgsql AS $$
BEGIN
  x := x * 2;
  RETURN x;
END $$;
CREATE FUNCTION visit(p_id int) RETURNS int LANGUAGE plpgsql AS $$
DECLARE
  total int := 1;
BEGIN
  total := total + p_id;
  total := twice(total);
  FOR step IN 1..3 LOOP
    total := total + step;
  END LOOP;
  RAISE NOTICE 'total %', total;
  INSERT INTO visits VALUES (p_id, total);
  RETURN total;
END $$;";

/// A schema of its own for each test.
struct Shop {
    source: DataSource,
}

impl Shop {
    async fn new(name: &str) -> Self {
        Self::new_in("ripgrip", name).await
    }

    async fn new_in(database: &str, name: &str) -> Self {
        let mut source = DataSource::new(Engine::Postgres);
        (source.host, source.port) = ("127.0.0.1".into(), 55433);
        (source.user, source.database) = ("postgres".into(), database.into());
        let mut session = Self::connect(&source).await;
        // Two tests at once must not both add the extension.
        let setup = ["SELECT pg_advisory_lock(1)", "CREATE EXTENSION IF NOT EXISTS pldbgapi"];
        let schema = [format!("DROP SCHEMA IF EXISTS {name} CASCADE"), format!("CREATE SCHEMA {name}")];
        for sql in setup.map(str::to_owned).into_iter().chain(schema) {
            session.query(&sql, Window::ALL).await.unwrap();
        }
        source.startup = format!("SET search_path = {name}, public");
        let mut shop = Self::connect(&source).await;
        for statement in ripgrip_sql::split(ROUTINES, Engine::Postgres.dialect()) {
            shop.query(&ROUTINES[statement.range], Window::ALL).await.unwrap();
        }
        Self { source }
    }

    async fn connect(source: &DataSource) -> Session {
        let mut credentials = Credentials::default();
        credentials.set(ripgrip_db::Secret::Password, Some("ripgrip".into()));
        Session::connect(source, &credentials, &Tunnels::default()).await.unwrap()
    }

    async fn subject(&self, name: &str, arguments: &str) -> Subject {
        let schema = self.source.startup.split([' ', ',']).nth(3).unwrap().to_owned();
        let kind = ObjectKind::Routine { kind: RoutineKind::Function, arguments: arguments.into() };
        let object = DbObject { schema, name: name.into(), kind };
        subject(&mut Self::connect(&self.source).await, &object).await.unwrap()
    }

    async fn start(&self, launch: Launch) -> (Option<Debugger>, Progress) {
        let (control, target) = (Self::connect(&self.source).await, Self::connect(&self.source).await);
        Debugger::start(control, target, launch).await.unwrap()
    }

    async fn count(&self) -> Value {
        let mut session = Self::connect(&self.source).await;
        let (results, _) = session.query("SELECT count(*) FROM visits", Window::ALL).await.unwrap();
        results[0].rows[0][0].clone()
    }
}

/// The text of the line where it waits.
fn line<'a>(subject: &'a Subject, pause: &Pause) -> &'a str {
    subject.ddl.lines().nth(subject.line_of(pause.frames[0].place)).unwrap().trim()
}

fn paused(progress: Progress) -> Pause {
    match progress {
        Progress::Paused(pause) => pause,
        Progress::Ended(ending) => panic!("has ended: {ending:?}"),
    }
}

fn ended(progress: Progress) -> Ending {
    match progress {
        Progress::Ended(ending) => ending,
        Progress::Paused(pause) => panic!("waits: {pause:?}"),
    }
}

fn variables(pause: &Pause) -> Vec<String> {
    pause.variables.iter().map(|own| format!("{} {} = {}", own.name, own.type_name, own.value)).collect()
}

#[tokio::test]
#[ignore = "needs the servers of compose.yaml"]
async fn goes_through_a_routine_step_by_step() {
    let shop = Shop::new("debug_steps").await;
    let (visit, twice) = (shop.subject("visit", "p_id integer").await, shop.subject("twice", "x integer").await);
    let calls = vec!["SELECT visit(4)".to_owned()];
    let launch = Launch { routine: visit.id, calls, breakpoints: Vec::new(), rolls_back: true };
    let (debugger, progress) = shop.start(launch).await;
    let mut debugger = debugger.expect("it waits");

    let pause = paused(progress);
    assert_eq!(line(&visit, &pause), "total := total + p_id;");
    assert_eq!(variables(&pause), ["p_id integer = 4", "total integer = 1", "step integer = NULL"]);
    let pause = paused(debugger.go(Step::Over).await.unwrap());
    assert_eq!(line(&visit, &pause), "total := twice(total);");

    let pause = paused(debugger.go(Step::Into).await.unwrap());
    assert_eq!((line(&twice, &pause), pause.frames.len()), ("x := x * 2;", 2));
    assert_eq!(debugger.subjects(&pause.frames).await.unwrap()[&visit.id].ddl, visit.ddl);
    let outside = debugger.look(1).await.unwrap();
    assert_eq!((outside[1].name.as_str(), outside[1].value.as_str()), ("total", "5"));
    debugger.look(0).await.unwrap();
    assert_eq!(debugger.set_variable(&pause.variables[0], "50").await.unwrap()[0].value, "50");

    let pause = paused(debugger.go(Step::Out).await.unwrap());
    assert_eq!(line(&visit, &pause), "FOR step IN 1..3 LOOP");
    assert_eq!(variables(&pause)[1], "total integer = 100");

    let ending = ended(debugger.go(Step::Resume).await.unwrap());
    assert_eq!(ending.result.unwrap().unwrap().rows, [[Value::Number("106".into())]]);
    assert_eq!(ending.messages, ["NOTICE: total 106"]);
    assert_eq!(shop.count().await, Value::Number("0".into()));
}

#[tokio::test]
#[ignore = "needs the servers of compose.yaml"]
async fn stops_at_breakpoints() {
    let mut shop = Shop::new("debug_breakpoints").await;
    // The user needs more time than this.
    shop.source.startup += "; SET statement_timeout = 300; SET idle_session_timeout = 300";
    let (visit, twice) = (shop.subject("visit", "p_id integer").await, shop.subject("twice", "x integer").await);
    let place = |subject: &Subject, text: &str| {
        let line = subject.ddl.lines().position(|line| line.contains(text)).unwrap();
        subject.breakpoint(subject.stop_near(line).unwrap())
    };
    let launch = Launch {
        routine: visit.id,
        calls: vec!["SELECT visit(4)".into()],
        breakpoints: vec![place(&twice, "RETURN x"), place(&visit, "total + step")],
        rolls_back: false,
    };
    let (debugger, progress) = shop.start(launch).await;
    let mut debugger = debugger.expect("it waits");
    assert_eq!(line(&twice, &paused(progress)), "RETURN x;");
    tokio::time::sleep(Duration::from_millis(500)).await;
    for step in ["1", "2"] {
        let pause = paused(debugger.go(Step::Resume).await.unwrap());
        assert_eq!((line(&visit, &pause), pause.variables[2].value.as_str()), ("total := total + step;", step));
    }
    debugger.set_breakpoint(place(&visit, "total + step"), false).await.unwrap();
    let pause = paused(debugger.go(Step::To(place(&visit, "INSERT"))).await.unwrap());
    assert_eq!(
        (line(&visit, &pause), pause.messages),
        ("INSERT INTO visits VALUES (p_id, total);", vec!["NOTICE: total 16".to_owned()])
    );
    ended(debugger.go(Step::Resume).await.unwrap());
    assert_eq!(shop.count().await, Value::Number("1".into()));
}

#[tokio::test]
#[ignore = "needs the servers of compose.yaml"]
async fn leaves_nothing_behind() {
    // In the same database, another test could clean up before this one has looked.
    let source = Shop::new("debug_ends").await.source;
    let _ = Shop::connect(&source).await.query("CREATE DATABASE forgotten", Window::ALL).await;
    let shop = Shop::new_in("forgotten", "debug_ends").await;
    let visit = shop.subject("visit", "p_id integer").await;
    let mut observer = Shop::connect(&shop.source).await;
    let mut running = async || {
        let sql = "SELECT count(*) FROM pg_stat_activity
                   WHERE application_name = 'ripgrip debugger' AND query LIKE '%debug_ends.visits%'";
        observer.query(sql, Window::ALL).await.unwrap().0[0].rows[0][0].clone()
    };

    // An app that ends before its debugger is there leaves a session that waits for one.
    let mut target = Shop::connect(&shop.source).await;
    let setup =
        format!("SELECT set_config('application_name', 'ripgrip debugger', false), pldbg_oid_debug({})", visit.id);
    target.query(&setup, Window::ALL).await.unwrap();
    let call = "INSERT INTO debug_ends.visits SELECT 0, visit(1)";
    let forgotten = tokio::spawn(async move { target.query(call, Window::ALL).await.map(|_| ()) });
    tokio::time::sleep(Duration::from_secs(6)).await;
    forgotten.abort();
    assert_eq!(running().await, Value::Number("1".into()));

    let launch = Launch { routine: visit.id, calls: vec![call.into()], breakpoints: Vec::new(), rolls_back: false };
    let (debugger, _) = shop.start(launch).await;
    debugger.expect("it waits").stop().await;
    assert_eq!(running().await, Value::Number("0".into()));
    assert_eq!(shop.count().await, Value::Number("0".into()));
}
