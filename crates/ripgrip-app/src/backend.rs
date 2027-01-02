//! Runs all database work away from the UI thread.
//!
//! The UI never blocks. It starts a [`Job`] or sends a [`Command`] to a
//! [`SessionHandle`]. The answers are awaited by tasks on the UI thread, so nothing
//! runs while the app is idle, except for what the [`Times`] of a data source ask for.

mod debug;
mod lend;
mod reach;

use std::{
    collections::HashMap,
    ops::Deref,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

use futures_util::FutureExt as _;
use gpui_kit::{App, AppContext as _, Context, Entity, Task, Window as UiWindow};
use ripgrip_db::{
    Canceller, Catalog, Credentials, DataSource, DbError, DbObject, Engine, ErrorKind, Finish, Isolation, LogEntry,
    LogStep, MemorySecrets, MssqlLogin, Outcome, PasswordFile, Plan, Proxy, ProxyLogin, Result, ResultSet, Secret,
    SecretStore, Session, SqlLog, Store, Submitted, Table, Times, Tunnels, VirtualKeys, Wanted, Window,
    change::ModuleText,
    channels::Heard,
    checkup::Checkup,
    choices::{Choices, ChoicesFrom},
    client_tools::{self, Installed, Tool, ToolRun},
    cloud::{self, Found},
    comments::Comments,
    compare::Comparison,
    compare_rows::{RowChanges, RowComparison, RowDifferences, compare_rows},
    connections,
    copy::{self, TableCopy},
    copy_result::ResultCopy,
    ddl_files::{self, FileChange, Spot},
    documents::{self, DocumentImport},
    dump::Dump,
    edit::{Edits, OutdatedCell},
    export::{FileExporter, FileFormat},
    export_options::Exported,
    export_tables::TablesExport,
    generate::{Generation, Model},
    grants::{Grantee, Grants, Securable},
    guess::{self, FieldGuess},
    import::Import,
    key_edit::KeyEdit,
    key_folders::Folder,
    key_memory::KeyMemory,
    keys::{Browse, KeyFacts, KeyKind},
    may_change_schema,
    records::{Layout, Preview},
    redefine::Redefined,
    related::{ChosenRows, Related},
    risks::{Sizes, TableName},
    roles::{Holding, Roles},
    script::Script,
    status::{ListedSession, ServerStatus, Stop},
    stream_groups::StreamGroups,
    structure::{Details, Structure},
    summary::{Subject, Summary},
    undo::{Change, Keeper, Kept, Undo},
    update::{Channel, Place, Ready, Update},
};
use ripgrip_sql::{StatementKind, statement_kind};
use tokio::{
    runtime::Runtime,
    sync::{Notify, mpsc, oneshot, watch},
};
use uuid::Uuid;

use self::lend::Lending;
pub use self::{
    debug::{DebugHandle, Order, Report},
    lend::{ToolEvent, can_be_lent},
};

use crate::journal::{Journal, Note, Writer};

/// The result of a background task. Await it on the UI thread.
pub type Job<T> = oneshot::Receiver<T>;

/// Cloning it gives another handle to the same threads and passwords.
#[derive(Clone)]
pub struct Backend {
    runtime: Arc<Threads>,
    access: Arc<Access>,
    /// Not a part of the access, as the server has that itself.
    lending: Arc<Lending>,
}

struct Threads(Option<Runtime>);

impl Deref for Threads {
    type Target = Runtime;

    fn deref(&self) -> &Runtime {
        self.0.as_ref().expect("only dropping it takes the runtime")
    }
}

impl Drop for Threads {
    /// Lets connections and tunnels close, but does not wait for a query of SQLite, which could
    /// keep the app from ending for as long as it runs.
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_timeout(Duration::from_secs(1));
        }
    }
}

/// What connecting takes besides the settings of a data source.
struct Access {
    /// The passwords that were typed in this run come before those in the keychain.
    memory: MemorySecrets,
    saved: Arc<dyn SecretStore>,
    /// The data source whose passwords a copy of it takes when it first needs them.
    originals: Mutex<HashMap<Uuid, Uuid>>,
    tunnels: Tunnels,
    proxy: Mutex<Option<Proxy>>,
    /// For servers that nobody has typed a password for.
    password_file: Mutex<Option<PasswordFile>>,
    /// All of them, for the queries that join their tables.
    sources: Mutex<Vec<DataSource>>,
    log: SqlLog,
    links: Links,
    /// Becomes true when the app ends. Every run of the debugger has a receiver.
    debuggers: watch::Sender<bool>,
}

/// The sessions of all tabs, to end those of a data source together.
#[derive(Default)]
struct Links {
    all: Mutex<Vec<Link>>,
    /// Hears when a connection begins or ends.
    changed: watch::Sender<()>,
}

struct Link {
    source: Uuid,
    commands: mpsc::WeakUnboundedSender<Command>,
    stopper: Stopper,
}

impl Links {
    fn add(&self, link: Link) {
        let mut all = self.all.lock().unwrap();
        // The others belong to tabs that are closed.
        all.retain(|link| link.commands.strong_count() > 0);
        all.push(link);
    }

    fn any(&self, source: Uuid, is_wanted: impl Fn(&Running) -> bool) -> bool {
        let all = self.all.lock().unwrap();
        let mut links = all.iter().filter(|link| link.source == source && link.commands.strong_count() > 0);
        links.any(|link| is_wanted(&link.stopper.running.lock().unwrap()))
    }
}

/// What a test of a connection has found.
pub struct Tested {
    /// Its name and version.
    pub server: String,
    /// With the tunnel, the encryption and the login.
    pub connected: Duration,
    /// How long one small question takes.
    pub answered: Duration,
}

impl Backend {
    pub fn new(saved: Arc<dyn SecretStore>) -> std::io::Result<Self> {
        let mut runtime = tokio::runtime::Builder::new_multi_thread();
        let runtime = runtime.worker_threads(4).thread_stack_size(WORKER_STACK).enable_all().build()?;
        let access = Arc::new(Access {
            memory: MemorySecrets::default(),
            saved,
            originals: Mutex::default(),
            tunnels: Tunnels::default(),
            proxy: Mutex::default(),
            password_file: Mutex::default(),
            sources: Mutex::default(),
            log: SqlLog::default(),
            links: Links::default(),
            debuggers: watch::Sender::default(),
        });
        Ok(Self { runtime: Arc::new(Threads(Some(runtime))), access, lending: Arc::default() })
    }

    /// What the app has run since it was started, the newest first.
    pub fn log(&self) -> Vec<LogEntry> {
        self.access.log.entries()
    }

    /// Keeps the passwords for this run, and in the keychain if the source asks for it.
    pub fn set_passwords(&self, source: &DataSource, passwords: &Credentials) -> Result<()> {
        let (id, access) = (source.root(), &self.access);
        let typed = || Secret::ALL.into_iter().filter_map(|secret| Some((secret, passwords.get(secret)?)));
        // They still work in this run if the keychain refuses them.
        typed().try_for_each(|(secret, password)| access.memory.set(id, secret, password))?;
        typed().try_for_each(|(secret, password)| match source.save_password {
            true => access.saved.set(id, secret, password),
            false => access.saved.remove(id, secret),
        })
    }

    /// The new data source `copy` has the passwords of `original` until the user types others.
    pub fn share_passwords(&self, original: Uuid, copy: Uuid) {
        self.access.originals.lock().unwrap().insert(copy, original);
    }

    pub fn shares_passwords(&self, copy: Uuid) -> bool {
        self.access.originals.lock().unwrap().contains_key(&copy)
    }

    /// Moves the known passwords after "save the passwords" was switched on or off.
    pub fn move_passwords(&self, source: &DataSource) -> Result<()> {
        let mut known = Credentials::default();
        for secret in Secret::ALL {
            let password = match self.access.memory.get(source.root(), secret)? {
                Some(password) => Some(password),
                None => self.access.saved.get(source.root(), secret)?,
            };
            known.set(secret, password);
        }
        self.set_passwords(source, &known)
    }

    pub fn forget_passwords(&self, source: &DataSource, secrets: impl IntoIterator<Item = Secret>) -> Result<()> {
        for secret in secrets {
            self.access.memory.remove(source.root(), secret)?;
            self.access.saved.remove(source.root(), secret)?;
        }
        Ok(())
    }

    /// All connections from now on go through it.
    pub fn use_proxy(&self, proxy: Option<Proxy>) {
        *self.access.proxy.lock().unwrap() = proxy;
    }

    /// Nothing reads such a file before this is called, so tests never see the one of the user.
    pub fn use_password_file(&self, file: Option<PasswordFile>) {
        *self.access.password_file.lock().unwrap() = file;
    }

    /// Why the password file does not count for this data source.
    pub fn password_file_problem(&self, source: &DataSource) -> Option<String> {
        let file = self.access.password_file.lock().unwrap().clone();
        file.filter(|_| source.engine.is_postgres_like())?.problem()
    }

    /// These are the data sources from now on.
    pub fn use_sources(&self, sources: &[DataSource]) {
        *self.access.sources.lock().unwrap() = sources.to_vec();
    }

    pub fn set_proxy_password(&self, password: Option<&str>) -> Result<()> {
        let (id, secret, access) = (ProxyLogin::ID, Secret::Password, &self.access);
        match password {
            Some(password) => {
                access.memory.set(id, secret, password)?;
                access.saved.set(id, secret, password)
            }
            None => {
                access.memory.remove(id, secret)?;
                access.saved.remove(id, secret)
            }
        }
    }

    pub fn introspect(&self, source: &DataSource, wanted: Wanted) -> Job<Result<Catalog>> {
        let (source, access) = (source.clone(), self.access.clone());
        self.ask(async move { connect(&source, &access).await?.introspect_with(&wanted).await })
    }

    pub fn ddl(&self, source: &DataSource, object: &DbObject) -> Job<Result<String>> {
        let (source, object, access) = (source.clone(), object.clone(), self.access.clone());
        self.ask(async move { connect(&source, &access).await?.ddl(&object).await })
    }

    /// See [`Session::redefine`](ripgrip_db::Session::redefine).
    pub fn redefine(
        &self,
        source: &DataSource,
        object: &DbObject,
        [known, text]: [String; 2],
        overwrite: bool,
    ) -> Job<Result<Redefined>> {
        let (source, object, access) = (source.clone(), object.clone(), self.access.clone());
        self.ask(async move { connect(&source, &access).await?.redefine(&object, &known, &text, overwrite).await })
    }

    pub fn comments(&self, source: &DataSource, object: &DbObject) -> Job<Result<Comments>> {
        let (source, object, access) = (source.clone(), object.clone(), self.access.clone());
        self.ask(async move { connect(&source, &access).await?.comments(&object).await })
    }

    pub fn module_text(&self, source: &DataSource, object: &DbObject) -> Job<Result<ModuleText>> {
        let (source, object, access) = (source.clone(), object.clone(), self.access.clone());
        self.ask(async move { connect(&source, &access).await?.module_text(&object).await })
    }

    /// The SQL of several objects, one below the other.
    pub fn ddl_of_all(&self, source: &DataSource, objects: Vec<DbObject>) -> Job<Result<String>> {
        let (source, access) = (source.clone(), self.access.clone());
        self.ask(async move {
            let mut session = connect(&source, &access).await?;
            let mut all = Vec::new();
            for object in &objects {
                all.push(session.ddl(object).await?);
            }
            Ok(all.join("\n"))
        })
    }

    pub fn structure(&self, source: &DataSource, schema: &str) -> Job<Result<Structure>> {
        let (source, schema, access) = (source.clone(), schema.to_owned(), self.access.clone());
        self.ask(async move { connect(&source, &access).await?.structure(&schema).await })
    }

    /// Where the SQL files of this data source write about an object.
    pub fn spots(&self, source: &DataSource, object: &DbObject) -> Job<Result<Vec<Spot>>> {
        let (source, object, access) = (source.clone(), object.clone(), self.access.clone());
        self.ask(async move { connect(&source, &access).await?.spots(&object).await })
    }

    /// How the SQL files of this data source have to change for the chosen differences.
    pub fn file_changes(
        &self,
        source: &DataSource,
        comparison: Arc<Comparison>,
        chosen: Vec<bool>,
    ) -> Job<Result<Vec<FileChange>>> {
        let source = source.clone();
        self.ask(async move {
            let model = ddl_files::read(&source).await?;
            ddl_files::changes(&source, &model, &comparison, |index| chosen[index])
        })
    }

    /// The SQL files that create a schema, for a data source that stands for them.
    pub fn files_of(&self, source: &DataSource, schema: &str, files: &DataSource) -> Job<Result<Vec<FileChange>>> {
        let (source, files) = (source.clone(), files.clone());
        let (schema, access) = (schema.to_owned(), self.access.clone());
        self.ask(async move {
            let structure = connect(&source, &access).await?.structure(&schema).await?;
            ddl_files::export(&files, &structure).await
        })
    }

    /// All that can be changed about a table.
    pub fn details(&self, source: &DataSource, schema: &str, table: Table) -> Job<Result<Details>> {
        let (source, schema, access) = (source.clone(), schema.to_owned(), self.access.clone());
        self.ask(async move { connect(&source, &access).await?.details(&schema, table).await })
    }

    /// Looks in the AWS account that this data source for DynamoDB belongs to.
    pub fn find_in_cloud(&self, account: &DataSource, regions: Vec<String>) -> Job<Result<Found>> {
        let (account, access) = (account.clone(), self.access.clone());
        self.ask(async move {
            let (credentials, proxy) = way_in(&account, Credentials::default(), &access).await?;
            cloud::find(&account, &regions, credentials.password.as_deref(), proxy.as_ref()).await
        })
    }

    pub fn aws_profiles(&self) -> Job<Vec<String>> {
        self.spawn(cloud::profiles())
    }

    /// Looks for the connections of other tools in the folder of the user.
    pub fn find_connections(&self, home: PathBuf) -> Job<Result<connections::Found>> {
        self.read(move |_| Ok(connections::find(&home)))
    }

    pub fn read_connections(&self, path: PathBuf) -> Job<Result<connections::Found>> {
        self.read(move |_| connections::read_file(&path))
    }

    /// Asks whether there is a newer version of the app than `current`.
    /// `place` is what the new version has to replace.
    pub fn look_for_update(
        &self,
        channel: Channel,
        current: &'static str,
        place: Option<Place>,
    ) -> Job<Result<Option<Update>>> {
        let access = self.access.clone();
        self.ask(async move {
            let proxy = proxy_login(&access, |_| true).await?;
            channel.check(current, place.as_ref(), proxy.as_ref()).await
        })
    }

    /// `loaded` counts the bytes. The download ends when nobody listens there any more.
    pub fn download_update(&self, update: Update, place: Place, loaded: watch::Sender<u64>) -> Job<Result<Ready>> {
        let access = self.access.clone();
        self.ask(async move {
            let proxy = proxy_login(&access, |_| true).await?;
            update.download(place, proxy.as_ref(), loaded).await
        })
    }

    /// Looks for the programs that can do this.
    pub fn installed(&self, tool: Tool, chosen: Option<PathBuf>) -> Job<Vec<Installed>> {
        self.spawn(client_tools::find(tool, chosen))
    }

    pub fn ask_program(&self, path: PathBuf) -> Job<Result<Installed>> {
        self.ask(async move { Installed::ask(&path).await })
    }

    pub fn grants(&self, source: &DataSource, on: Securable) -> Job<Result<Grants>> {
        let (source, access) = (source.clone(), self.access.clone());
        self.ask(async move { connect(&source, &access).await?.grants(&on).await })
    }

    pub fn roles(&self, source: &DataSource) -> Job<Result<Roles>> {
        let (source, access) = (source.clone(), self.access.clone());
        self.ask(async move { connect(&source, &access).await?.roles().await })
    }

    pub fn holdings(&self, source: &DataSource, grantee: Grantee) -> Job<Result<Vec<Holding>>> {
        let (source, access) = (source.clone(), self.access.clone());
        self.ask(async move { connect(&source, &access).await?.holdings(&grantee).await })
    }

    /// Reads the start of a file that is going to be imported.
    pub fn preview(&self, path: PathBuf, layout: Option<Layout>) -> Job<Result<Preview>> {
        self.read(move |_| Preview::read(&path, layout))
    }

    /// The first documents of a file, if it has JSON.
    pub fn json_documents(&self, path: PathBuf) -> Job<Result<Option<Vec<String>>>> {
        self.read(move |_| documents::json_documents(&path))
    }

    /// Reads all of such a file. This stops when nobody waits for it any more.
    pub fn guess(&self, path: PathBuf, layout: Layout) -> Job<Result<Vec<FieldGuess>>> {
        self.read(move |is_awaited| guess::guess(&path, &layout, is_awaited))
    }

    /// Tries a data source that is still being edited, so the typed passwords are not saved.
    pub fn test(&self, source: &DataSource, typed: Credentials) -> Job<Result<Tested>> {
        let (source, access) = (source.clone(), self.access.clone());
        self.ask(async move {
            // This is about who the user is now, and not about who it was an hour ago.
            ripgrip_db::forget_tokens();
            let started = Instant::now();
            let mut session = connect_with(&source, typed, &access).await?;
            let connected = started.elapsed();
            let started = Instant::now();
            // Some do not tell, but the connection works all the same.
            let server = session.server().await.unwrap_or_else(|_| source.engine.label().to_owned());
            Ok(Tested { server, connected, answered: started.elapsed() })
        })
    }

    fn ask<T: Send + 'static>(&self, task: impl Future<Output = Result<T>> + Send + 'static) -> Job<Result<T>> {
        self.spawn(async move { caught(task).await? })
    }

    /// Reads a file. `work` can ask whether somebody still waits for the result.
    fn read<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn Fn() -> bool) -> Result<T> + Send + 'static,
    ) -> Job<Result<T>> {
        let (sender, receiver) = oneshot::channel();
        self.runtime.spawn_blocking(move || {
            let result = catch_unwind(AssertUnwindSafe(|| work(&|| !sender.is_closed())));
            sender.send(result.unwrap_or_else(|_| Err(mistake())))
        });
        receiver
    }

    fn spawn<T: Send + 'static>(&self, task: impl Future<Output = T> + Send + 'static) -> Job<T> {
        let (sender, receiver) = oneshot::channel();
        self.runtime.spawn(async move {
            // The receiver is gone when the user closed the dialog or tab. Fine.
            let _ = sender.send(task.await);
        });
        receiver
    }

    /// The user has checked the fingerprint of an SSH server.
    pub fn accept_key(&self, fingerprint: &str) {
        self.access.tunnels.accept(fingerprint);
    }

    /// Whether a tab has a connection to this data source now.
    pub fn is_connected(&self, source: Uuid) -> bool {
        self.access.links.any(source, |running| running.canceller.is_some())
    }

    /// Whether something runs there that the user would miss.
    pub fn is_at_work(&self, source: Uuid) -> bool {
        self.access.links.any(source, |running| running.is_at_work)
    }

    /// Returns something new whenever a connection begins or ends.
    pub fn connections(&self) -> watch::Receiver<()> {
        self.access.links.changed.subscribe()
    }

    /// Ends the sessions of a data source. A tab connects again when it needs to.
    pub fn disconnect(&self, source: Uuid) {
        let links = self.access.links.all.lock().unwrap();
        for link in links.iter().filter(|link| link.source == source) {
            let Some(commands) = link.commands.upgrade() else { continue };
            link.stopper.leaving.send_replace(true);
            let _ = commands.send(Command::Disconnect);
            link.stopper.leave();
        }
    }

    /// Creates a session for one tab. It connects when the first command arrives,
    /// and `handle` gets everything it reports.
    pub fn session<T: 'static>(
        &self,
        source: &DataSource,
        window: &UiWindow,
        cx: &mut Context<T>,
        handle: fn(&mut T, Event, &mut UiWindow, &mut Context<T>),
    ) -> SessionHandle {
        self.session_in(cx.new(Journal::new), source, window, cx, handle)
    }

    /// The same, but it goes on with the journal of another session.
    pub fn session_in<T: 'static>(
        &self,
        journal: Entity<Journal>,
        source: &DataSource,
        window: &UiWindow,
        cx: &mut Context<T>,
        handle: fn(&mut T, Event, &mut UiWindow, &mut Context<T>),
    ) -> SessionHandle {
        let (mut session, mut events) = self.start(journal, source, cx);
        session._events = cx.spawn_in(window, async move |tab, cx| {
            while let Some(event) = events.recv().await {
                if tab.update_in(cx, |tab, window, cx| handle(tab, event, window, cx)).is_err() {
                    break;
                }
            }
        });
        session
    }

    /// Creates a session that belongs to no window.
    pub fn session_of<T: 'static>(
        &self,
        journal: Entity<Journal>,
        source: &DataSource,
        cx: &mut Context<T>,
        handle: fn(&mut T, Event, &mut Context<T>),
    ) -> SessionHandle {
        let (mut session, mut events) = self.start(journal, source, cx);
        session._events = cx.spawn(async move |owner, cx| {
            while let Some(event) = events.recv().await {
                if owner.update(cx, |owner, cx| handle(owner, event, cx)).is_err() {
                    break;
                }
            }
        });
        session
    }

    /// The caller has to deliver the events.
    fn start(
        &self,
        journal: Entity<Journal>,
        source: &DataSource,
        cx: &App,
    ) -> (SessionHandle, mpsc::UnboundedReceiver<Event>) {
        let (commands, inbox) = mpsc::unbounded_channel();
        let (sender, events) = mpsc::unbounded_channel();
        let runtime = self.runtime.handle().clone();
        let leaving = watch::Sender::default();
        let stopper = Stopper { running: Arc::default(), connecting: Arc::default(), leaving, runtime };
        let link = Link { source: source.root(), commands: commands.downgrade(), stopper: stopper.clone() };
        self.access.links.add(link);
        let actor = Actor {
            source: source.clone(),
            access: self.access.clone(),
            session: None,
            loss: None,
            reached: 0,
            manual: false,
            isolation: source.isolation,
            schema: None,
            events: sender,
            writer: journal.read(cx).writer(source, stopper.clone()),
            stopper: stopper.clone(),
        };
        self.runtime.spawn(actor.run(inbox));
        (SessionHandle { commands, stopper, journal, _events: Task::ready(()) }, events)
    }
}

/// Makes an error of a mistake in this app. Otherwise the one who asked would wait for an answer forever.
async fn caught<T>(work: impl Future<Output = T>) -> Result<T> {
    AssertUnwindSafe(work).catch_unwind().await.map_err(|_| mistake())
}

fn mistake() -> DbError {
    let message = "This stopped because of a mistake in ripgrip. The log file has more about it.";
    DbError::new(ErrorKind::Connection, message)
}

async fn connect(source: &DataSource, access: &Arc<Access>) -> Result<Session> {
    connect_with(source, Credentials::default(), access).await
}

/// What it takes to connect. Looks up the passwords that are not in `typed`.
async fn way_in(
    source: &DataSource,
    typed: Credentials,
    access: &Arc<Access>,
) -> Result<(Credentials, Option<ProxyLogin>)> {
    let mut credentials = typed;
    for secret in Secret::ALL {
        let is_needed = match secret {
            Secret::Password => source.takes_password(),
            Secret::Ssh => source.ssh.is_some(),
        };
        if is_needed && credentials.get(secret).is_none() {
            credentials.set(secret, known_password(source, secret, access).await?);
        }
    }
    // This one is never kept, as the file can have another one tomorrow.
    if credentials.password.as_deref().unwrap_or_default().is_empty()
        && let Some(file) = access.password_file.lock().unwrap().as_ref()
    {
        credentials.password = file.password(source).or(credentials.password);
    }
    // The login address of Microsoft can be behind it, also if the server is not.
    let asks_microsoft = source.mssql.login == MssqlLogin::ServicePrincipal;
    let proxy = proxy_login(access, |proxy| asks_microsoft || proxy.is_for(source)).await?;
    Ok((credentials, proxy))
}

/// The proxy of the user, if it is wanted for this.
async fn proxy_login(access: &Arc<Access>, is_wanted: impl Fn(&Proxy) -> bool) -> Result<Option<ProxyLogin>> {
    let proxy = access.proxy.lock().unwrap().clone().filter(is_wanted);
    Ok(match proxy {
        Some(proxy) if proxy.user.is_empty() => Some(ProxyLogin { proxy, password: None }),
        Some(proxy) => {
            let password = saved_password(ProxyLogin::ID, Secret::Password, access).await?;
            Some(ProxyLogin { proxy, password })
        }
        None => None,
    })
}

async fn connect_with(source: &DataSource, typed: Credentials, access: &Arc<Access>) -> Result<Session> {
    if source.joins {
        return reach::join(access, None);
    }
    if source.is_written() {
        return Session::connect(source, &typed, &access.tunnels).await;
    }
    let (credentials, proxy) = way_in(source, typed, access).await?;
    let (name, started) = (format!("{} {}", source.engine.label(), source.title()), Instant::now());
    let session = Session::connect_through(proxy.as_ref(), source, &credentials, &access.tunnels).await;
    let session = session.map_err(|error| match access.password_file.lock().unwrap().as_ref() {
        Some(file) => file.explain(error, source, credentials.password.as_deref()),
        None => error,
    });
    match &session {
        Ok(_) => log::info!("{name}: connected in {} ms", started.elapsed().as_millis()),
        Err(error) => log::warn!("{name}: not connected: {}", error.message),
    }
    let mut session = session?;
    session.log_to(&access.log, source);
    Ok(session)
}

async fn known_password(source: &DataSource, secret: Secret, access: &Arc<Access>) -> Result<Option<String>> {
    let id = source.root();
    let own = match source.save_password {
        true => saved_password(id, secret, access).await?,
        false => access.memory.get(id, secret)?,
    };
    if own.is_some() {
        return Ok(own);
    }
    let mut original = id;
    loop {
        // A copy can have copies as well.
        let next = access.originals.lock().unwrap().get(&original).copied();
        let Some(next) = next else { return Ok(None) };
        original = next;
        let Some(password) = saved_password(original, secret, access).await? else { continue };
        // The dialog can test a copy that is never added. Nothing would remove its password again.
        if access.sources.lock().unwrap().iter().any(|source| source.id == id) {
            access.memory.set(id, secret, &password)?;
            if source.save_password {
                let (store, password) = (access.clone(), password.clone());
                let saving = tokio::task::spawn_blocking(move || store.saved.set(id, secret, &password)).await;
                saving.map_err(|e| DbError::new(ErrorKind::Io, e.to_string()))??;
            }
        }
        return Ok(Some(password));
    }
}

async fn saved_password(id: Uuid, secret: Secret, access: &Arc<Access>) -> Result<Option<String>> {
    let typed = access.memory.get(id, secret)?;
    if typed.is_some() {
        return Ok(typed);
    }
    // The keychain can show a prompt and block for as long as the user likes.
    let store = access.clone();
    let saved = tokio::task::spawn_blocking(move || store.saved.get(id, secret))
        .await
        .map_err(|e| DbError::new(ErrorKind::Io, e.to_string()))?;
    // The user may have refused access. Then the server misses the password, and that makes
    // the app ask for it.
    let saved = saved.unwrap_or_default();
    if let Some(password) = &saved {
        access.memory.set(id, secret, password)?;
    }
    Ok(saved)
}

#[derive(Clone)]
pub enum Command {
    /// Runs statements in order and stops at the first error.
    Run {
        statements: Vec<String>,
        window: Window,
        /// Otherwise, a query over several data sources uses the rows that it has read before.
        afresh: bool,
        /// Gets the rows that the statements change.
        keeper: Option<Keeper>,
    },
    /// Asks for the plans of statements. `analyze` runs them, and undoes their changes.
    Explain {
        statements: Vec<String>,
        analyze: bool,
    },
    /// Submits grid edits: either all of them, or none. This ends with [`Event::Applied`] or [`Event::Outdated`].
    Apply {
        edits: Edits,
        keeper: Option<Keeper>,
    },
    /// Submits the edits of a value of Redis. This also ends with [`Event::Applied`].
    ChangeKey(KeyEdit),
    /// Groups the keys of Redis by their names, from where the last call has ended.
    ReadFolders(Option<Vec<u8>>),
    /// Goes on measuring the keys of Redis, up to this many.
    MeasureKeys(Box<KeyMemory>, u64),
    /// Finds the rows of other tables that belong to these, also through virtual keys. It stops when the handle is
    /// dropped.
    FindRelated(Box<ChosenRows>, VirtualKeys),
    /// Finds out what fits into a table. It stops when the handle is dropped.
    Learn(DbObject),
    /// Listens to channels of Redis. The session does nothing else until its handle is dropped, or
    /// until [`Event::ListeningEnded`].
    Listen(Vec<Vec<u8>>),
    /// Reads which channels of Redis somebody listens to.
    ReadChannels,
    /// Sends a message through a channel of Redis.
    Publish {
        channel: Vec<u8>,
        text: String,
    },
    /// Reads the groups of a stream of Redis, and what is in this one.
    ReadGroups {
        key: Vec<u8>,
        group: Option<Vec<u8>>,
    },
    /// Asks the server how it is doing.
    ReadStatus,
    /// Looks for what is wrong with these tables.
    CheckUp(Arc<Catalog>),
    /// Asks how large these tables are.
    Weigh(Vec<TableName>),
    Summarize(Subject),
    /// Asks what can stand in a column.
    FindChoices {
        from: ChoicesFrom,
        search: String,
    },
    /// Stops sessions of that server, or only what they run.
    Stop {
        sessions: Vec<ListedSession>,
        stop: Stop,
    },
    /// Asks about a key of Redis. Without an answer, there is no event.
    DescribeKey {
        key: Vec<u8>,
        kind: KeyKind,
    },
    /// Runs commands that make this key of Redis, if there is none of this name. This also ends with
    /// [`Event::Applied`].
    MakeKey {
        name: String,
        commands: Vec<String>,
    },
    /// Changes the structure. This also ends with [`Event::Applied`].
    Execute(Vec<String>),
    Count(String),
    /// Counts the rows of a query.
    CountRows(String),
    /// Reads a page of the keys of Redis, or of a value.
    Browse {
        browse: Browse,
        window: Window,
    },
    Work {
        work: Arc<Work>,
        /// Set by the user interface when the work has to stop. Cancelling the running
        /// statement is not enough, as the session may be between two of them.
        stop: Arc<AtomicBool>,
    },
    /// Compares a table with one of another data source, or of this one.
    CompareRows {
        comparison: Box<RowComparison>,
        model: Box<DataSource>,
        stop: Arc<AtomicBool>,
    },
    /// Compares the rows that a statement has changed with those that are in the table now.
    FindUndo {
        store: Store,
        change: Box<Change>,
        table: Box<Table>,
        with_newer: bool,
    },
    /// Runs these one after the other, and goes on after one that fails. Each has an
    /// [`Event::Finished`].
    Search {
        statements: Vec<String>,
        window: Window,
        /// Ends a statement that takes longer.
        time: Duration,
        stop: Arc<AtomicBool>,
    },
    Export {
        rows: Rows,
        table: Exported,
        format: FileFormat,
        path: PathBuf,
    },
    SetManual(bool),
    /// How much the transactions see of others, and `None` for what the server does by itself.
    SetIsolation(Option<Isolation>),
    SetTimes(Times),
    /// Chooses what names without a schema mean, also for the next connection. `None` is where a session starts.
    SetSchema(Option<String>),
    /// Does something in another schema, and then goes back. A result belongs to the one that its SQL ran in.
    Within {
        schema: Option<String>,
        back: Option<String>,
        command: Box<Command>,
    },
    Commit,
    Rollback,
    /// Ends the connection.
    Disconnect,
}

impl Command {
    /// Whether the user would miss it if it stopped in the middle.
    fn is_work(&self) -> bool {
        match self {
            Command::Within { command, .. } => command.is_work(),
            Command::Run { .. }
            | Command::Apply { .. }
            | Command::ChangeKey(_)
            | Command::MakeKey { .. }
            | Command::Execute(_)
            | Command::Work { .. }
            | Command::Export { .. }
            | Command::Commit => true,
            _ => false,
        }
    }
}

/// What an export writes.
#[derive(Clone)]
pub enum Rows {
    OfQuery(String),
    OfRedis(Browse),
}

/// Something that can take long, and counts what it has done.
pub enum Work {
    Import(Import),
    ImportDocuments(DocumentImport),
    Generate(Generation),
    Copy {
        /// Those that others refer to come first.
        copies: Vec<TableCopy>,
        /// The data source of the old tables, if the session cannot read it.
        from: Option<Box<DataSource>>,
    },
    CopyResult {
        copy: ResultCopy,
        /// The data source of the result, if the session needs something from it.
        from: Option<Box<DataSource>>,
    },
    Dump(Dump),
    ExportTables(Box<TablesExport>),
    Tool(Box<ToolRun>),
    Script(Script),
    ChangeRows(RowChanges),
}

impl Work {
    /// Whether some of it stays if it fails.
    /// Whether the user wants the same in the next place, also if this one fails.
    pub fn goes_on(&self) -> bool {
        matches!(self, Work::Script(script) if script.keep_going)
    }

    pub fn leaves_parts(&self) -> bool {
        match self {
            // What MongoDB did is taken back afterwards, and that can fail.
            Work::Script(_) | Work::ImportDocuments(_) => true,
            Work::Copy { copies, .. } => copies.len() > 1,
            Work::Tool(run) => matches!(run.job, client_tools::Job::Restore { is_together: false, .. }),
            _ => false,
        }
    }
}

pub enum Event {
    Finished(Box<Execution>),
    Explained {
        /// Position in [`Command::Explain`].
        index: usize,
        result: Result<Plan>,
    },
    /// All statements are done, or one has failed.
    RunDone,
    /// Names without a schema mean those in this one now, or what they mean in a new session.
    Schema(Result<Option<String>>),
    Applied(Result<()>),
    /// Nothing was submitted, as somebody else has changed these cells.
    Outdated(Vec<OutdatedCell>),
    Counted(Result<String>),
    Browsed {
        result: Result<ResultSet>,
        notices: Vec<String>,
    },
    /// With where to go on, if there are more keys.
    Folders(Result<(Folder, Option<Vec<u8>>)>),
    KeysMeasured(Result<Box<KeyMemory>>),
    RelatedFound(Result<Box<Related>>),
    Learned(Result<Box<Model>>),
    Heard(Vec<Heard>),
    ListeningEnded(DbError),
    Channels(Result<ResultSet>),
    /// With how many have got the message.
    Published(Result<u64>),
    Groups(Result<StreamGroups>),
    Status(Result<ServerStatus>),
    CheckedUp(Result<Checkup>),
    Weighed(Result<Sizes>),
    Summarized(Result<Summary>),
    ChoicesFound(Result<Choices>),
    Stopped {
        stop: Stop,
        result: Result<Outcome>,
    },
    KeyDescribed {
        key: Vec<u8>,
        facts: KeyFacts,
    },
    Exported(Result<(PathBuf, Outcome)>),
    /// How far [`Command::Work`], [`Command::CompareRows`] or [`Command::FindRelated`] is.
    Progress(usize),
    /// So many rows of a table are here, for a query over several data sources.
    Loading {
        table: String,
        rows: usize,
    },
    Compared(Box<Compared>),
    UndoFound(Box<Result<Undo>>),
    WorkDone(Result<Outcome>),
    Transaction {
        open: bool,
        result: Result<()>,
    },
    /// The user has ended the connection. The next command opens a new one.
    Disconnected,
}

impl Event {
    /// What has gone wrong with something that the user has asked for, and the statement if it is
    /// known.
    fn failure(&self) -> Option<(Option<&str>, &DbError)> {
        let (sql, error) = match self {
            Event::Finished(execution) => (Some(execution.sql.as_str()), execution.result.as_ref().err()),
            Event::Explained { result, .. } => (None, result.as_ref().err()),
            Event::Applied(result) | Event::Transaction { result, .. } => (None, result.as_ref().err()),
            Event::Exported(result) => (None, result.as_ref().err()),
            Event::Schema(result) => (None, result.as_ref().err()),
            _ => return None,
        };
        Some((sql, error?))
    }
}

/// What was compared, with the result. An error names the data source that it is about.
pub type Compared = Result<(RowComparison, RowDifferences), (Uuid, DbError)>;

pub struct Execution {
    /// Position in [`Command::Run`] or [`Command::Search`].
    pub index: usize,
    pub sql: String,
    pub window: Window,
    pub result: Result<(Vec<ResultSet>, Finish)>,
    pub notices: Vec<String>,
    pub elapsed: Duration,
}

/// A query over several data sources runs sessions inside of a session. Without optimization that needs more than
/// the usual 2 MB on Linux. The system only takes the memory that is really used.
const WORKER_STACK: usize = 8 * 1024 * 1024;

/// Often enough for a number that counts up. The work can do hundreds of steps a second,
/// and each event draws the window again.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// How many messages of channels go into one event.
const MAX_HEARD: usize = 1000;

/// The UI side of a session.
pub struct SessionHandle {
    commands: mpsc::UnboundedSender<Command>,
    stopper: Stopper,
    /// What the session has done.
    pub journal: Entity<Journal>,
    /// Delivers the events for as long as this handle lives.
    _events: Task<()>,
}

impl Drop for SessionHandle {
    /// Nobody hears any more what comes of the work, so the server should not go on with it.
    fn drop(&mut self) {
        let running = self.stopper.running.lock().unwrap();
        let can_stop = running.is_busy && !running.is_ending;
        drop(running);
        if can_stop {
            self.stopper.cancel();
        }
    }
}

impl SessionHandle {
    pub fn send(&self, command: Command) {
        // The actor runs until this handle is dropped, so sending cannot fail.
        let _ = self.commands.send(command);
    }

    /// Stops the running statement. Its `Finished` event then reports the cancel.
    pub fn cancel(&self) {
        self.stopper.cancel();
    }
}

/// Stops whatever a session runs at the time.
#[derive(Clone)]
pub struct Stopper {
    running: Arc<Mutex<Running>>,
    /// Ends the wait for a connection.
    connecting: Arc<Notify>,
    /// Is true until the session has ended because the user wants that.
    leaving: watch::Sender<bool>,
    runtime: tokio::runtime::Handle,
}

#[derive(Default)]
struct Running {
    /// `None` without a connection.
    canceller: Option<Canceller>,
    is_busy: bool,
    /// The user would miss what runs now.
    is_at_work: bool,
    /// The transaction ends right now, as the user wants.
    is_ending: bool,
    /// When the user wanted to stop what runs now.
    stopped: Option<Instant>,
}

/// Another click after this time means that the first one did not help.
const SECOND_THOUGHT: Duration = Duration::from_secs(2);

impl Stopper {
    /// The second time closes the connection. The server may not answer any more, but it may also just
    /// undo a large change, so only the user can tell.
    pub fn cancel(&self) {
        let mut running = self.running.lock().unwrap();
        let Some(canceller) = running.canceller.clone() else { return self.connecting.notify_waiters() };
        match running.stopped {
            Some(at) if at.elapsed() >= SECOND_THOUGHT => canceller.give_up(),
            Some(_) => {}
            None => {
                running.stopped = running.is_busy.then(Instant::now);
                self.runtime.spawn(async move { canceller.cancel().await });
            }
        }
    }

    /// Stops what runs before the connection ends. A server that does not answer to that is not waited for.
    fn leave(&self) {
        if !self.running.lock().unwrap().is_busy {
            return;
        }
        self.cancel();
        let running = self.running.clone();
        self.runtime.spawn(async move {
            tokio::time::sleep(SECOND_THOUGHT).await;
            let running = running.lock().unwrap();
            if let Some(canceller) = running.canceller.as_ref().filter(|_| running.stopped.is_some()) {
                canceller.give_up();
            }
        });
    }

    fn is_leaving(&self) -> bool {
        *self.leaving.borrow()
    }

    /// Waits until the user wants the connection to end.
    async fn left(&self) {
        let _ = self.leaving.subscribe().wait_for(|leaving| *leaving).await;
    }

    fn is_stopped(&self) -> bool {
        self.running.lock().unwrap().stopped.is_some()
    }

    /// Something new begins to run, or nothing does.
    fn set_busy(&self, command: Option<&Command>) {
        let mut running = self.running.lock().unwrap();
        (running.is_busy, running.stopped) = (command.is_some(), None);
        running.is_at_work = command.is_some_and(Command::is_work);
        running.is_ending = matches!(command, Some(Command::Commit | Command::Rollback));
    }
}

/// The time that a server has to answer a sign of life.
const ANSWER_TIME: Duration = Duration::from_secs(10);

/// Owns one session and works through its commands one by one.
struct Actor {
    source: DataSource,
    access: Arc<Access>,
    session: Option<Session>,
    /// More than the connection was lost while there was nothing to do. The next command has to say
    /// so, as it could otherwise run in another database than the user thinks.
    loss: Option<DbError>,
    /// The statement of the command that runs now, or that has run last.
    reached: usize,
    manual: bool,
    isolation: Option<Isolation>,
    /// The one to enter after connecting.
    schema: Option<String>,
    stopper: Stopper,
    events: mpsc::UnboundedSender<Event>,
    writer: Writer,
}

impl Actor {
    async fn run(mut self, mut inbox: mpsc::UnboundedReceiver<Command>) {
        while let Some(command) = self.next(&mut inbox).await {
            self.stopper.set_busy(Some(&command));
            self.reached = 0;
            let (again, started) = (command.clone(), Instant::now());
            if let Err(mut error) = caught(self.work_on(command)).await {
                if let Some(loss) = self.session.as_ref().and_then(Session::loss) {
                    error.message.push_str(&format!("\n{loss}"));
                }
                // Nobody knows what the session is in the middle of. Without one, the same command does nothing but
                // tell the error, in the way that its tab waits for.
                self.forget_session();
                let answer = Err(error.message.clone());
                self.writer.write(Note::Step(LogStep::Ended {
                    at: SystemTime::now(),
                    took: started.elapsed(),
                    answer,
                }));
                self.loss = Some(error);
                let _ = caught(self.work_on(again)).await;
            }
        }
        self.forget_session();
    }

    async fn work_on(&mut self, command: Command) {
        match command {
            Command::Run { statements, window, afresh, keeper } => {
                // Without a new place for its rows, there is no session either.
                if afresh && self.session.as_mut().is_some_and(|session| session.forget_rows().is_err()) {
                    self.forget_session();
                }
                self.run_all(statements, window, keeper).await;
            }
            Command::Search { statements, window, time, stop } => {
                self.search(statements, window, time, &stop).await;
            }
            Command::Explain { statements, analyze } => self.explain_all(statements, analyze).await,
            Command::Apply { edits, keeper } => {
                let result = match self.session().await {
                    Ok(session) => session.submit(&edits, keeper.as_ref()).await,
                    Err(error) => Err(error),
                };
                match result {
                    Ok(Submitted::Saved(kept)) => {
                        self.tell_kept(kept);
                        self.applied(Ok(()));
                    }
                    Ok(Submitted::Outdated(cells)) => {
                        self.emit(Event::Outdated(cells));
                        self.emit_transaction(Ok(()));
                    }
                    Err(error) => self.applied(Err(error)),
                }
            }
            Command::ChangeKey(edit) => {
                let result = match self.session().await {
                    Ok(session) => session.change_key(&edit).await,
                    Err(error) => Err(error),
                };
                self.applied(result);
            }
            Command::ReadFolders(from) => {
                let result = match self.session().await {
                    Ok(session) => session.key_folders(from).await,
                    Err(error) => Err(error),
                };
                self.drop_broken(&result);
                self.emit(Event::Folders(result));
            }
            Command::MeasureKeys(found, most) => {
                let result = match self.session().await {
                    Ok(session) => session.key_memory(*found, most).await.map(Box::new),
                    Err(error) => Err(error),
                };
                self.drop_broken(&result);
                self.emit(Event::KeysMeasured(result));
            }
            Command::FindRelated(rows, keys) => {
                let progress = self.progress(Arc::default());
                let result = match self.session().await {
                    Ok(session) => session.find_related(&rows, &keys, progress).await.map(Box::new),
                    Err(error) => Err(error),
                };
                // It has settings now that only fit such a search.
                self.forget_session();
                self.emit(Event::RelatedFound(result));
            }
            Command::Learn(table) => {
                let result = match self.session().await {
                    Ok(session) => session.learn(&table.schema, &table.name).await.map(Box::new),
                    Err(error) => Err(error),
                };
                self.drop_broken(&result);
                self.emit(Event::Learned(result));
            }
            Command::Listen(names) => self.listen(&names).await,
            Command::ReadChannels => {
                let result = match self.session().await {
                    Ok(session) => session.channels().await,
                    Err(error) => Err(error),
                };
                self.drop_broken(&result);
                self.emit(Event::Channels(result));
            }
            Command::Publish { channel, text } => {
                let result = match self.session().await {
                    Ok(session) => session.publish(&channel, &text).await,
                    Err(error) => Err(error),
                };
                self.drop_broken(&result);
                self.emit(Event::Published(result));
            }
            Command::ReadGroups { key, group } => {
                let result = match self.session().await {
                    Ok(session) => session.stream_groups(&key, group.as_deref()).await,
                    Err(error) => Err(error),
                };
                self.drop_broken(&result);
                self.emit(Event::Groups(result));
            }
            Command::ReadStatus => {
                let result = match self.session().await {
                    Ok(session) => session.status().await,
                    Err(error) => Err(error),
                };
                self.drop_broken(&result);
                self.emit(Event::Status(result));
            }
            Command::CheckUp(catalog) => {
                let result = match self.session().await {
                    Ok(session) => session.checkup(&catalog).await,
                    Err(error) => Err(error),
                };
                self.drop_broken(&result);
                self.emit(Event::CheckedUp(result));
            }
            Command::Weigh(tables) => {
                let times = self.source.times;
                let result = match self.session().await {
                    Ok(session) => times.limit(session.canceller(), session.table_sizes(&tables)).await,
                    Err(error) => Err(error),
                };
                self.drop_broken(&result);
                self.emit(Event::Weighed(result));
            }
            Command::Summarize(subject) => {
                let times = self.source.times;
                let result = match self.session().await {
                    Ok(session) => times.limit(session.canceller(), session.summarize(&subject)).await,
                    Err(error) => Err(error),
                };
                self.drop_broken(&result);
                self.emit(Event::Summarized(result));
            }
            Command::FindChoices { from, search } => {
                let times = self.source.times;
                let result = match self.session().await {
                    Ok(session) => times.limit(session.canceller(), session.choices(&from, &search)).await,
                    Err(error) => Err(error),
                };
                self.drop_broken(&result);
                self.emit(Event::ChoicesFound(result));
            }
            Command::Stop { sessions, stop } => {
                let result = match self.session().await {
                    Ok(session) => session.stop(&sessions, stop).await,
                    Err(error) => Err(error),
                };
                self.drop_broken(&result);
                self.emit(Event::Stopped { stop, result });
            }
            Command::DescribeKey { key, kind } => {
                let result = match self.session().await {
                    Ok(session) => session.key_facts(&key, kind).await,
                    Err(error) => Err(error),
                };
                self.drop_broken(&result);
                if let Ok(facts) = result {
                    self.emit(Event::KeyDescribed { key, facts });
                }
            }
            Command::MakeKey { name, commands } => {
                let result = match self.session().await {
                    Ok(session) => session.make_key(name.as_bytes(), &commands).await,
                    Err(error) => Err(error),
                };
                self.applied(result);
            }
            Command::Execute(statements) => {
                let result = match self.session().await {
                    Ok(session) => session.execute(&statements).await,
                    Err(error) => Err(error),
                };
                self.applied(result);
            }
            Command::Count(sql) => {
                let result = self.count(&sql).await;
                self.drop_broken(&result);
                self.emit(Event::Counted(result));
                self.emit_transaction(Ok(()));
            }
            Command::CountRows(sql) => {
                let result = self.count_rows(&sql).await;
                self.drop_broken(&result);
                self.emit(Event::Counted(result));
                self.emit_transaction(Ok(()));
            }
            Command::Browse { browse, window } => {
                let result = match self.session().await {
                    Ok(session) => session.browse(&browse, window).await,
                    Err(error) => Err(error),
                };
                let notices = self.session.as_mut().map(Session::take_notices).unwrap_or_default();
                self.drop_broken(&result);
                self.emit(Event::Browsed { result, notices });
            }
            Command::Export { rows, table, format, path } => {
                let result = self.export(&rows, table, format, &path).await.map(|outcome| (path, outcome));
                self.drop_broken(&result);
                self.emit(Event::Exported(result));
                self.emit_transaction(Ok(()));
            }
            Command::CompareRows { comparison, model, stop } => {
                let progress = self.progress(stop);
                let found = self.compare_rows(&comparison, &model, progress).await;
                self.emit(Event::Compared(Box::new(found.map(|found| (*comparison, found)))));
            }
            Command::FindUndo { store, change, table, with_newer } => {
                let source = self.source.clone();
                let result = match self.session().await {
                    Ok(session) => session.find_undo(&store, &source, &change, &table, with_newer).await,
                    Err(error) => Err(error),
                };
                self.drop_broken(&result);
                self.emit(Event::UndoFound(Box::new(result)));
            }
            Command::Work { work, stop } => {
                let progress = self.progress(stop);
                let result = self.work(&work, progress).await;
                self.drop_broken(&result);
                self.emit(Event::WorkDone(result));
            }
            Command::SetManual(manual) => {
                self.manual = manual;
                // Without a connection, `session` applies the mode on connecting.
                let result = match &mut self.session {
                    Some(session) => session.set_manual(manual).await,
                    None => Ok(()),
                };
                self.emit_transaction(result);
            }
            Command::SetIsolation(isolation) => {
                let result = match &mut self.session {
                    Some(session) => session.set_isolation(isolation).await,
                    None => Ok(()),
                };
                // The next session would not start with one that the server refuses.
                if !result.as_ref().is_err_and(|error| error.kind == ErrorKind::Query) {
                    self.isolation = isolation;
                }
                self.emit_transaction(result);
            }
            Command::SetTimes(times) => self.source.times = times,
            Command::Disconnect => {
                self.stopper.leaving.send_replace(false);
                // The user was asked about a transaction, but not about `USE` or a temporary table.
                let traces = self.session.as_ref().filter(|session| session.has_traces()).and_then(Session::loss);
                if self.session.is_some() {
                    self.writer.write(Note::Left);
                }
                self.forget_session();
                self.loss = traces.map(DbError::not_run_after).or(self.loss.take());
                self.emit(Event::Disconnected);
                self.emit_transaction(Ok(()));
            }
            Command::SetSchema(schema) => {
                let entered = match &mut self.session {
                    Some(session) => session.enter_schema(schema.as_deref()).await,
                    None => Ok(()),
                };
                self.drop_broken(&entered);
                let entered = entered.map(|()| schema);
                if let Ok(schema) = &entered {
                    self.schema = schema.clone();
                }
                self.emit(Event::Schema(entered));
            }
            Command::Within { schema, back, command } => {
                let entered = match self.session().await {
                    Ok(session) => session.enter_schema(schema.as_deref()).await,
                    Err(error) => Err(error),
                };
                self.drop_broken(&entered);
                // Without a schema at the start, the SQL has named each one that it needs. Otherwise the command
                // tells the error in its own way.
                self.loss = entered.err().filter(|error| schema.is_some() || error.kind != ErrorKind::Query);
                Box::pin(self.work_on(*command)).await;
                if let Some(session) = &mut self.session
                    && session.enter_schema(back.as_deref()).await.is_err()
                    && let Ok(now) = session.current_schema().await
                {
                    self.schema = now.clone();
                    self.emit(Event::Schema(Ok(now)));
                }
            }
            Command::Commit => {
                let result = match &mut self.session {
                    Some(session) => session.commit().await,
                    // There may have been something to commit.
                    None => self.loss.take().map_or(Ok(()), Err),
                };
                self.emit_transaction(result);
            }
            Command::Rollback => {
                let before = self.schema_now().await;
                let result = match &mut self.session {
                    Some(session) => session.rollback().await,
                    None => Ok(()),
                };
                self.follow_schema(before).await;
                self.emit_transaction(result);
            }
        }
    }

    /// Waits for the next command, and looks after the connection until then.
    async fn next(&mut self, inbox: &mut mpsc::UnboundedReceiver<Command>) -> Option<Command> {
        self.stopper.set_busy(None);
        let rested = Instant::now();
        let mut asked = rested;
        loop {
            let times = self.source.times;
            let after = |start: Instant, seconds: Option<u32>| Some(start + Duration::from_secs(seconds?.into()));
            let (ask_at, close_at) = match &self.session {
                Some(session) if session.is_replaceable() => {
                    (after(asked, times.keep_alive), after(rested, times.idle))
                }
                Some(_) => (after(asked, times.keep_alive), None),
                None => (None, None),
            };
            let Some(next) = ask_at.into_iter().chain(close_at).min() else { return inbox.recv().await };
            // Only the waiting ends early. A question that is given up would break the connection.
            tokio::select! {
                biased;
                command = inbox.recv() => return command,
                () = tokio::time::sleep_until(next.into()) => {}
            }
            if close_at == Some(next) {
                self.forget_session();
                self.writer.write(Note::Closed(rested.elapsed()));
            } else {
                self.ask_for_life().await;
                asked = Instant::now();
            }
        }
    }

    async fn ask_for_life(&mut self) {
        let Some(session) = &mut self.session else { return };
        let answer = tokio::time::timeout(ANSWER_TIME, session.ping()).await;
        let answer = answer.unwrap_or_else(|_| Err(DbError::new(ErrorKind::Connection, "The server does not answer")));
        // A server that refuses the question is there.
        if let Err(error) = answer
            && error.kind == ErrorKind::Connection
        {
            let loss = session.loss();
            self.forget_session();
            let told = [Some(error.message.as_str()), loss].into_iter().flatten().collect::<Vec<_>>().join("\n");
            self.writer.write(Note::Lost(told));
            self.loss = loss.map(DbError::not_run_after);
            self.emit_transaction(Ok(()));
        }
    }

    /// Passes on what comes through these channels, until nobody wants to know it any more.
    async fn listen(&mut self, names: &[Vec<u8>]) {
        let (events, stopper) = (self.events.clone(), self.stopper.clone());
        let (sender, mut heard) = mpsc::unbounded_channel();
        let listening = async {
            match self.session().await {
                Ok(session) => session.listen(names, move |heard| _ = sender.send(heard)).await,
                Err(error) => error,
            }
        };
        // A channel can carry thousands of messages a second, and each event draws the window again.
        let passing_on = async {
            let mut batch = Vec::new();
            while heard.recv_many(&mut batch, MAX_HEARD).await > 0 {
                let _ = events.send(Event::Heard(std::mem::take(&mut batch)));
                tokio::time::sleep(PROGRESS_INTERVAL).await;
            }
            std::future::pending::<()>().await;
        };
        let error = tokio::select! {
            error = listening => error,
            () = passing_on => return,
            () = events.closed() => return,
            () = stopper.left() => DbError::new(ErrorKind::Cancelled, "Disconnected"),
        };
        let rest: Vec<Heard> = std::iter::from_fn(|| heard.try_recv().ok()).collect();
        self.emit(Event::Heard(rest));
        let ended: Result<()> = Err(error);
        self.drop_broken(&ended);
        if let Err(error) = ended {
            self.emit(Event::ListeningEnded(error));
        }
    }

    /// Tells the user interface how far it is, and returns `false` when that wants to stop.
    fn progress(&self, stop: Arc<AtomicBool>) -> impl FnMut(usize) -> bool + Send + use<> {
        let (events, stopper, mut shown) = (self.events.clone(), self.stopper.clone(), Instant::now());
        move |count| {
            if shown.elapsed() >= PROGRESS_INTERVAL {
                shown = Instant::now();
                let _ = events.send(Event::Progress(count));
            }
            // Nobody receives the events if the window is closed.
            !events.is_closed() && !stop.load(Ordering::Relaxed) && !stopper.is_leaving()
        }
    }

    /// Both tables are read at the same time, so each takes a session of its own.
    async fn compare_rows(
        &mut self,
        comparison: &RowComparison,
        model: &DataSource,
        progress: impl FnMut(usize) -> bool,
    ) -> std::result::Result<RowDifferences, (Uuid, DbError)> {
        let id = self.source.id;
        let here = |error| (id, error);
        self.loss.take().map_or(Ok(()), Err).map_err(here)?;
        let target = connect(&self.source, &self.access).await.map_err(here)?;
        let model = connect(model, &self.access).await.map_err(|error| (model.id, error))?;
        compare_rows(comparison, model, target, progress).await.map_err(here)
    }

    fn tell_kept(&self, kept: Option<Kept>) {
        if let Some(kept) = kept {
            self.writer.write(Note::Kept(kept));
        }
    }

    fn applied(&mut self, result: Result<()>) {
        self.drop_broken(&result);
        self.emit(Event::Applied(result));
        self.emit_transaction(Ok(()));
    }

    async fn work(&mut self, work: &Work, progress: impl FnMut(usize) -> bool + Send) -> Result<Outcome> {
        match work {
            Work::Import(import) => self.session().await?.import(import, progress).await,
            Work::ImportDocuments(import) => self.session().await?.import_documents(import, progress).await,
            Work::Generate(generation) => self.session().await?.generate(generation, progress).await,
            Work::Copy { copies, from } => {
                let mut progress = progress;
                let (mut done, mut count) = (Vec::new(), 0);
                for (index, copy) in copies.iter().enumerate() {
                    let copied = match self.reader(from.as_deref()).await {
                        Ok(reader) => {
                            self.session().await?.copy_table(copy, reader, |more| progress(count + more)).await
                        }
                        Err(error) => Err(error),
                    };
                    // It may have the time zone of the other data source now.
                    self.forget_session();
                    let outcome = copied.map_err(|error| copy::stopped_at(copies, index, error))?;
                    count += outcome.count;
                    done.push(outcome);
                }
                Ok(copy::together(done))
            }
            Work::CopyResult { copy, from } => {
                let reader = self.reader(from.as_deref()).await?;
                let copied = self.session().await?.copy_result(copy, reader, progress).await;
                // It may have the time zone of the other data source now.
                self.forget_session();
                copied
            }
            Work::Dump(dump) => {
                let dumped = self.session().await?.dump(dump, progress).await;
                // It has settings now that only fit a dump.
                self.forget_session();
                dumped
            }
            Work::ExportTables(export) => self.session().await?.export_tables(export, progress).await,
            Work::Tool(run) => {
                self.loss.take().map_or(Ok(()), Err)?;
                let (credentials, proxy) = way_in(&self.source, Credentials::default(), &self.access).await?;
                run.run(&self.source, &credentials, proxy.as_ref(), &self.access.tunnels, progress).await
            }
            Work::ChangeRows(changes) => self.session().await?.change_rows(changes, progress).await,
            Work::Script(script) => {
                let run = self.session().await?.run_script(script, progress).await;
                // The file can have changed any setting.
                self.forget_session();
                run
            }
        }
    }

    async fn reader(&mut self, source: Option<&DataSource>) -> Result<Option<Session>> {
        match source {
            Some(source) => connect(source, &self.access).await.map(Some),
            None => Ok(None),
        }
    }

    async fn run_all(&mut self, statements: Vec<String>, window: Window, keeper: Option<Keeper>) {
        let times = self.source.times;
        for (index, sql) in statements.into_iter().enumerate().skip(self.reached) {
            self.reached = index;
            // Nobody receives the events if the tab is closed.
            if self.events.is_closed() {
                return;
            }
            let started = Instant::now();
            // The one before can end right when somebody wants to stop it.
            let is_stopped = self.stopper.is_stopped();
            // What `LPOP` has taken away is nowhere else any more, so there is no second page to load.
            let takes_away = self.source.engine == Engine::Redis
                && statement_kind(&sql, self.source.engine.dialect()) != StatementKind::Query;
            let window = if takes_away { Window { limit: None, ..window } } else { window };
            let may_move = may_change_schema(&sql, self.source.engine);
            let before = if may_move { self.schema_now().await } else { None };
            let result = match (self.session().await, &keeper) {
                _ if is_stopped => Err(DbError::new(ErrorKind::Cancelled, "Cancelled")),
                (Ok(session), Some(keeper)) => {
                    times.limit(session.canceller(), session.query_keeping(&sql, window, keeper)).await
                }
                (Ok(session), None) => {
                    let result = times.limit(session.canceller(), session.query(&sql, window)).await;
                    result.map(|done| (done, None))
                }
                (Err(error), _) => Err(error),
            };
            let elapsed = started.elapsed();
            let result = result.map(|(done, kept)| {
                self.tell_kept(kept);
                done
            });
            let notices = self.session.as_mut().map(Session::take_notices).unwrap_or_default();
            let failed = result.is_err();
            // The next command of the user must not run in another database without a word.
            if result.as_ref().is_err_and(|error| error.kind == ErrorKind::Connection)
                && let Some(loss) = self.session.as_ref().and_then(Session::loss)
                && !self.source.engine.is_relational()
            {
                self.writer.write(Note::Lost(loss.into()));
            }
            self.drop_broken(&result);
            if may_move && !failed {
                self.follow_schema(before).await;
            }
            self.emit(Event::Finished(Box::new(Execution { index, sql, window, result, notices, elapsed })));
            self.emit_transaction(Ok(()));
            if failed {
                break;
            }
        }
        self.emit(Event::RunDone);
    }

    async fn search(&mut self, statements: Vec<String>, window: Window, time: Duration, stop: &AtomicBool) {
        for (index, sql) in statements.into_iter().enumerate().skip(self.reached) {
            self.reached = index;
            // Nobody receives the events if the tab is closed.
            if stop.load(Ordering::Relaxed) || self.events.is_closed() {
                break;
            }
            let started = Instant::now();
            let result = match self.session().await {
                Ok(session) => session.query_within(time, &sql, window).await,
                Err(error) => Err(error),
            };
            let elapsed = started.elapsed();
            let notices = self.session.as_mut().map(Session::take_notices).unwrap_or_default();
            self.drop_broken(&result);
            // Without a server, there is no answer from the next table either.
            let is_over =
                result.as_ref().is_err_and(|error| !matches!(error.kind, ErrorKind::Query | ErrorKind::Cancelled));
            self.emit(Event::Finished(Box::new(Execution { index, sql, window, result, notices, elapsed })));
            if is_over {
                break;
            }
        }
        self.emit(Event::RunDone);
    }

    async fn explain_all(&mut self, statements: Vec<String>, analyze: bool) {
        let times = self.source.times;
        for (index, sql) in statements.into_iter().enumerate().skip(self.reached) {
            self.reached = index;
            let result = match self.session().await {
                Ok(session) => times.limit(session.canceller(), session.explain(&sql, analyze)).await,
                Err(error) => Err(error),
            };
            self.drop_broken(&result);
            let failed = result.is_err();
            self.emit(Event::Explained { index, result });
            if failed {
                break;
            }
        }
        self.emit(Event::RunDone);
    }

    /// `None` if the server does not tell, such as in a transaction after an error.
    async fn schema_now(&mut self) -> Option<Option<String>> {
        if !self.source.engine.enters_schemas() {
            return None;
        }
        self.session.as_mut()?.current_schema().await.ok()
    }

    /// Tells if a statement has chosen another schema than that from before it.
    async fn follow_schema(&mut self, before: Option<Option<String>>) {
        let Some(now) = self.schema_now().await else { return };
        // Without an answer from before, only a schema that was chosen can be gone.
        if before.map_or(self.schema.is_some() && self.schema != now, |before| before != now) {
            self.schema = now.clone();
            self.emit(Event::Schema(Ok(now)));
        }
    }

    /// A lost connection cannot recover. The next command opens a new one.
    fn drop_broken<T>(&mut self, result: &Result<T>) {
        if result.as_ref().is_err_and(|e| e.kind == ErrorKind::Connection) {
            self.forget_session();
        }
    }

    fn forget_session(&mut self) {
        self.session = None;
        if self.stopper.running.lock().unwrap().canceller.take().is_some() {
            self.access.links.changed.send_replace(());
        }
    }

    async fn count(&mut self, sql: &str) -> Result<String> {
        let times = self.source.times;
        let session = self.session().await?;
        let (results, _) = times.limit(session.canceller(), session.query(sql, Window::first(1))).await?;
        let cell = results.first().and_then(|r| r.rows.first()).and_then(|row| row.first());
        Ok(cell.and_then(ripgrip_db::Value::display).unwrap_or_default())
    }

    async fn count_rows(&mut self, sql: &str) -> Result<String> {
        let times = self.source.times;
        let session = self.session().await?;
        times.limit(session.canceller(), session.count_rows(sql)).await.map(|count| count.to_string())
    }

    async fn export(&mut self, rows: &Rows, table: Exported, format: FileFormat, path: &Path) -> Result<Outcome> {
        let engine = self.source.engine;
        let session = self.session().await?;
        let mut exporter = FileExporter::create(path, format, engine, table)?;
        match rows {
            Rows::OfQuery(sql) => session.run(sql, Window::ALL, &mut exporter).await.map(|_| ())?,
            Rows::OfRedis(browse) => session.browse_into(browse, Window::ALL, &mut exporter).await.map(|_| ())?,
        }
        exporter.finish()
    }

    async fn session(&mut self) -> Result<&mut Session> {
        // What still has to be done waits behind the end of this session.
        if self.stopper.is_leaving() {
            return Err(DbError::new(ErrorKind::Cancelled, "Disconnected"));
        }
        if let Some(loss) = self.loss.take() {
            return Err(loss);
        }
        if self.session.is_none() {
            let started = Instant::now();
            // That of the last session would be taken for this one.
            self.stopper.running.lock().unwrap().canceller = None;
            let session = match self.source.joins {
                true => reach::join(&self.access, Some(self.events.clone())),
                false => tokio::select! {
                    session = connect(&self.source, &self.access) => session,
                    () = self.stopper.connecting.notified() => Err(DbError::new(ErrorKind::Cancelled, "Cancelled")),
                    () = self.stopper.left() => Err(DbError::new(ErrorKind::Cancelled, "Disconnected")),
                },
            };
            self.writer.write(match &session {
                Ok(_) => Note::Connected(started.elapsed()),
                Err(error) => Note::Refused(error.message.clone()),
            });
            let (mut session, writer) = (session?, self.writer.clone());
            session.tell(Arc::new(move |step| writer.write(Note::Step(step))));
            if let Some(schema) = &self.schema
                && let Err(error) = session.enter_schema(Some(schema)).await
            {
                // It is gone, so the next try has to work without it. The user hears about it now.
                if error.kind == ErrorKind::Query {
                    self.schema = None;
                    self.emit(Event::Schema(Ok(None)));
                }
                return Err(error);
            }
            if self.isolation != self.source.isolation {
                session.set_isolation(self.isolation).await?;
            }
            if self.manual {
                session.set_manual(true).await?;
            }
            self.stopper.running.lock().unwrap().canceller = Some(session.canceller());
            self.session = Some(session);
            self.access.links.changed.send_replace(());
        }
        Ok(self.session.as_mut().expect("connected above"))
    }

    /// With its connection, a transaction is gone too. Otherwise nobody could end it any more.
    fn emit_transaction(&mut self, result: Result<()>) {
        self.drop_broken(&result);
        let open = self.session.as_ref().is_some_and(Session::in_transaction);
        self.emit(Event::Transaction { open, result });
    }

    fn emit(&self, event: Event) {
        if let Some((sql, error)) = event.failure() {
            self.writer.write(Note::Failed { sql: sql.map(str::to_owned), message: error.message.clone() });
        }
        let _ = self.events.send(event);
    }
}
