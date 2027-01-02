//! The session that a console runs its SQL in. Several consoles can share one, and then all of
//! them see its open transaction and its temporary tables.

use std::time::{Duration, Instant};

use gpui_kit::{AnyWindowHandle, App, Context, Entity, EntityId, Global, Subscription, Task, WeakEntity, prelude::*};
use ripgrip_db::{Affected, DataSource, Isolation};
use uuid::Uuid;

use crate::{
    backend::{Command, Event, SessionHandle},
    console::ConsoleTab,
    journal::Journal,
    language::{time_span, tr},
    settings::{self, settings},
    tasks::{Origin, Tasks},
    workspace::Workspace,
};

const MINUTE: Duration = Duration::from_secs(60);

/// All sessions of consoles, in every window. Those who watch this hear when a transaction begins,
/// ends or was left open for long.
#[derive(Default)]
pub struct Sessions(Vec<WeakEntity<ConsoleSession>>);

impl Global for Sessions {}

/// A console, and the window that its dialogs belong into.
#[derive(Clone)]
pub struct User {
    pub console: WeakEntity<ConsoleTab>,
    pub window: AnyWindowHandle,
}

pub struct ConsoleSession {
    source: DataSource,
    workspace: Entity<Workspace>,
    handle: SessionHandle,
    pub manual: bool,
    pub isolation: Option<Isolation>,
    /// What names without a schema mean, if that is not the default one of the data source.
    schema: Option<String>,
    transaction: Option<OpenTransaction>,
    /// What the explorer has to load again.
    changed: Affected,
    /// Works for one of the users. Until that is done, the others have to wait.
    pub is_busy: bool,
    users: Vec<User>,
    /// Who hears what comes of the last command.
    asker: Option<User>,
    _settings_changed: Subscription,
}

struct OpenTransaction {
    since: Instant,
    /// Runs out when nobody has used the transaction for long. `None` after that, as the user is
    /// only told once.
    reminder: Option<Task<()>>,
    /// Draws the age again each minute.
    _clock: Task<()>,
}

impl ConsoleSession {
    pub fn open(
        source: &DataSource,
        manual: bool,
        schema: Option<String>,
        workspace: &Entity<Workspace>,
        cx: &mut App,
    ) -> Entity<Self> {
        let backend = workspace.read(cx).backend.clone();
        let session = cx.new(|cx| Self {
            source: source.clone(),
            workspace: workspace.clone(),
            handle: backend.session_of(cx.new(Journal::new), source, cx, Self::on_event),
            manual,
            isolation: source.isolation,
            schema: schema.clone(),
            transaction: None,
            changed: Affected::Nothing,
            is_busy: false,
            users: Vec::new(),
            asker: None,
            _settings_changed: settings::observe(cx, Self::remind_later),
        });
        session.update(cx, |_, cx| cx.on_release(|_, cx| _ = cx.default_global::<Sessions>()).detach());
        session.read(cx).handle.send(Command::SetManual(manual));
        if schema.is_some() {
            session.read(cx).handle.send(Command::SetSchema(schema));
        }
        let sessions = &mut cx.default_global::<Sessions>().0;
        sessions.retain(|session| session.upgrade().is_some());
        sessions.push(session.downgrade());
        session
    }

    /// The other sessions of this data source, each with the consoles that use it.
    pub fn others(session: &Entity<Self>, cx: &App) -> Vec<(Entity<Self>, Vec<Entity<ConsoleTab>>)> {
        let source = session.read(cx).source.id;
        let others = Self::all(cx).filter(|other| other != session);
        let others = others.filter(|other| other.read(cx).source.id == source);
        others.map(|other| (other.clone(), other.read(cx).users())).filter(|(_, users)| !users.is_empty()).collect()
    }

    /// Those with a transaction that was left open for long.
    pub fn forgotten(cx: &App) -> Vec<Entity<Self>> {
        let is_wanted = settings(cx).tell_transaction_after.is_some();
        let is_told = |open: &OpenTransaction| open.reminder.is_none();
        let told = Self::all(cx).filter(|session| session.read(cx).transaction.as_ref().is_some_and(is_told));
        told.filter(|_| is_wanted).collect()
    }

    /// Those of these data sources that have an open transaction.
    pub fn with_transaction(sources: &[Uuid], cx: &App) -> Vec<Entity<Self>> {
        let sessions = Self::all(cx).filter(|session| session.read(cx).in_transaction());
        sessions.filter(|session| sources.contains(&session.read(cx).source.root())).collect()
    }

    fn all(cx: &App) -> impl Iterator<Item = Entity<Self>> {
        cx.try_global::<Sessions>().into_iter().flat_map(|sessions| &sessions.0).filter_map(WeakEntity::upgrade)
    }

    /// The open consoles that use it.
    pub fn users(&self) -> Vec<Entity<ConsoleTab>> {
        self.users.iter().filter_map(|user| user.console.upgrade()).collect()
    }

    pub fn enter(&mut self, user: User, cx: &mut Context<Self>) {
        // What a closed console has started would run for nobody, and the others would have to wait for it.
        if let Some(console) = user.console.upgrade() {
            let id = console.entity_id();
            let stop = move |session: &mut Self, _: &mut ConsoleTab, _: &mut Context<Self>| {
                let is_asker = session.asker.as_ref().is_some_and(|asker| asker.console.entity_id() == id);
                if session.is_busy && is_asker {
                    session.cancel();
                }
            };
            cx.observe_release(&console, stop).detach();
        }
        self.users.push(user);
        cx.notify();
    }

    pub fn leave(&mut self, console: EntityId, cx: &mut Context<Self>) {
        self.users.retain(|user| user.console.entity_id() != console);
        cx.notify();
    }

    /// Connects again with other settings. The first of its users that notices the change does this
    /// for all of them.
    ///
    /// Another name or colour does not end the session, as its temporary tables would be gone.
    pub fn follow(&mut self, source: &DataSource, cx: &mut Context<Self>) {
        let old = std::mem::replace(&mut self.source, source.clone());
        let connects_anew = !old.connects_like(source);
        // Going back to automatic commits would commit what is open, and nobody has asked for that.
        let has_other_mode = old.manual_commit != source.manual_commit && (connects_anew || !self.in_transaction());
        if has_other_mode {
            self.manual = source.manual_commit;
        }
        if old.isolation != source.isolation {
            self.isolation = source.isolation;
        }
        if connects_anew {
            let backend = self.workspace.read(cx).backend.clone();
            self.handle = backend.session_of(self.journal(), source, cx, Self::on_event);
            if self.isolation != source.isolation {
                self.handle.send(Command::SetIsolation(self.isolation));
            }
            // Another database has its own schemas.
            self.schema.take_if(|_| old.database != source.database || old.engine != source.engine);
            if self.schema.is_some() {
                self.handle.send(Command::SetSchema(self.schema.clone()));
            }
        }
        if old.times != source.times && !connects_anew {
            self.handle.send(Command::SetTimes(source.times));
        }
        if has_other_mode || connects_anew {
            self.handle.send(Command::SetManual(self.manual));
        }
        cx.notify();
    }

    /// Starts something that ends with an event. It has to be over before the next one.
    pub fn start(&mut self, command: Command, user: User, cx: &mut Context<Self>) {
        self.is_busy = true;
        self.tell(command, user);
        cx.notify();
    }

    pub fn finish(&mut self, cx: &mut Context<Self>) {
        self.is_busy = false;
        self.remind_later(cx);
        cx.notify();
    }

    pub fn tell(&mut self, command: Command, user: User) {
        self.asker = Some(user);
        self.handle.send(command);
    }

    /// What names without a schema mean, and `None` for the default of the data source.
    pub fn schema(&self) -> Option<&str> {
        self.schema.as_deref()
    }

    pub fn journal(&self) -> Entity<Journal> {
        self.handle.journal.clone()
    }

    pub fn cancel(&self) {
        self.handle.cancel();
    }

    // ------------------------------------------------------------------------
    // The open transaction
    // ------------------------------------------------------------------------

    pub fn in_transaction(&self) -> bool {
        self.transaction.is_some()
    }

    /// For how many seconds the transaction is open, without those of a minute that is not over.
    pub fn open_for(&self, cx: &App) -> Option<u64> {
        let age = cx.background_executor().now().saturating_duration_since(self.transaction.as_ref()?.since);
        Some(age.as_secs() / 60 * 60)
    }

    pub fn transaction_title(&self, cx: &App) -> String {
        let name = match self.users().as_slice() {
            [console] => console.read(cx).name(),
            _ => self.source.title(),
        };
        tr!("Open transaction in {name}", name)
    }

    /// The console that has used it last, or another one if that is closed.
    fn last_user(&self) -> Option<User> {
        let asker = self.asker.as_ref().map(|user| user.console.entity_id());
        let users = self.users.iter().filter(|user| user.console.upgrade().is_some());
        users.max_by_key(|user| Some(user.console.entity_id()) == asker).cloned()
    }

    /// The tab to go to for what is open here.
    pub fn origin(&self) -> Option<Origin> {
        self.last_user().map(|user| Origin::Tab(user.console.entity_id()))
    }

    /// Commits or rolls back for somebody who is not in a console.
    pub fn end_transaction(&mut self, command: Command) {
        if let Some(user) = self.last_user() {
            self.tell(command, user);
        }
    }

    fn remind_later(&mut self, cx: &mut Context<Self>) {
        let Some(reminder) = self.transaction.as_mut().and_then(|open| open.reminder.as_mut()) else { return };
        *reminder = match settings(cx).tell_transaction_after {
            Some(seconds) => cx.spawn(async move |session, cx| {
                cx.background_executor().timer(Duration::from_secs(seconds.into())).await;
                let _ = session.update(cx, Self::remind);
            }),
            None => Task::ready(()),
        };
    }

    fn remind(&mut self, cx: &mut Context<Self>) {
        // The end of the statement starts the wait again.
        let Some(open) = self.transaction.as_mut().filter(|_| !self.is_busy) else { return };
        open.reminder = None;
        cx.default_global::<Sessions>();
        let is_away = settings(cx).tell_after.is_some() && cx.active_window().is_none();
        if let Some((origin, seconds)) = self.origin().zip(self.open_for(cx)).filter(|_| is_away) {
            let body = tr!("Open for {time}", time = time_span(seconds));
            Tasks::tell(self.transaction_title(cx).into(), body.into(), origin, cx);
        }
    }

    /// A statement has run.
    pub fn follow_statement(&mut self, sql: &str, cx: &App) {
        let catalog = self.workspace.read(cx).catalog(self.source.id);
        let changed = Affected::by(sql, self.source.engine, catalog, self.schema.as_deref());
        self.changed.add(changed);
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        if let Event::Transaction { open, .. } = &event {
            if *open != self.in_transaction() {
                self.transaction = open.then(|| OpenTransaction::begin(cx));
                self.remind_later(cx);
                cx.default_global::<Sessions>();
            }
            // Other sessions only see the new structure after the commit.
            if !open {
                let (id, changed) = (self.source.id, std::mem::replace(&mut self.changed, Affected::Nothing));
                self.workspace.update(cx, |workspace, cx| workspace.follow_change(id, changed, cx));
            }
            cx.notify();
        }
        if let Event::Schema(Ok(schema)) = &event {
            if let Some(schema) = schema {
                self.workspace.update(cx, |workspace, cx| workspace.need_schema(self.source.id, schema, cx));
            }
            let catalog = self.workspace.read(cx).catalog(self.source.id);
            let default = catalog.and_then(|catalog| catalog.default_schema.as_ref());
            self.schema = schema.clone().filter(|schema| Some(schema) != default);
            cx.notify();
        }
        let Some(User { console, window }) = self.asker.clone() else { return };
        let Some(console) = console.upgrade() else {
            // Its console is closed, so nobody else would tell that the work is over.
            if matches!(
                event,
                Event::RunDone
                    | Event::Applied(_)
                    | Event::Outdated(_)
                    | Event::Exported(_)
                    | Event::Weighed(_)
                    | Event::Counted(_)
            ) {
                self.finish(cx);
            }
            return;
        };
        // The console reads this session, which is not possible before this is over.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                console.update(cx, |console, cx| console.on_event(event, window, cx));
            });
        });
    }
}

impl OpenTransaction {
    fn begin(cx: &mut Context<ConsoleSession>) -> Self {
        let clock = cx.spawn(async move |session, cx| {
            loop {
                cx.background_executor().timer(MINUTE).await;
                if session.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
        Self { since: cx.background_executor().now(), reminder: Some(Task::ready(())), _clock: clock }
    }
}
