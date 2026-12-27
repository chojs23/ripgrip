//! The session that a console runs its SQL in. Several consoles can share one, and then all of
//! them see its open transaction and its temporary tables.

use gpui_kit::{AnyWindowHandle, App, Context, Entity, EntityId, Global, WeakEntity, prelude::*};
use ripgrip_db::DataSource;

use crate::{
    backend::{Command, Event, SessionHandle},
    console::ConsoleTab,
    journal::Journal,
    workspace::Workspace,
};

/// All sessions of consoles, in every window.
#[derive(Default)]
struct Sessions(Vec<WeakEntity<ConsoleSession>>);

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
    pub in_transaction: bool,
    /// A statement changed the structure, so the explorer has to load it again.
    pub schema_changed: bool,
    /// Works for one of the users. Until that is done, the others have to wait.
    pub is_busy: bool,
    users: Vec<User>,
    /// Who hears what comes of the last command.
    asker: Option<User>,
}

impl ConsoleSession {
    pub fn open(source: &DataSource, manual: bool, workspace: &Entity<Workspace>, cx: &mut App) -> Entity<Self> {
        let backend = workspace.read(cx).backend.clone();
        let session = cx.new(|cx| Self {
            source: source.clone(),
            workspace: workspace.clone(),
            handle: backend.session_of(cx.new(Journal::new), source, cx, Self::on_event),
            manual,
            in_transaction: false,
            schema_changed: false,
            is_busy: false,
            users: Vec::new(),
            asker: None,
        });
        session.read(cx).handle.send(Command::SetManual(manual));
        let sessions = &mut cx.default_global::<Sessions>().0;
        sessions.retain(|session| session.upgrade().is_some());
        sessions.push(session.downgrade());
        session
    }

    /// The other sessions of this data source, each with the consoles that use it.
    pub fn others(session: &Entity<Self>, cx: &App) -> Vec<(Entity<Self>, Vec<Entity<ConsoleTab>>)> {
        let source = session.read(cx).source.id;
        let all = cx.try_global::<Sessions>().into_iter().flat_map(|sessions| &sessions.0);
        let others = all.filter_map(WeakEntity::upgrade).filter(|other| other != session);
        let others = others.filter(|other| other.read(cx).source.id == source);
        others.map(|other| (other.clone(), other.read(cx).users())).filter(|(_, users)| !users.is_empty()).collect()
    }

    /// The open consoles that use it.
    pub fn users(&self) -> Vec<Entity<ConsoleTab>> {
        self.users.iter().filter_map(|user| user.console.upgrade()).collect()
    }

    pub fn enter(&mut self, user: User, cx: &mut Context<Self>) {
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
        let has_other_mode = old.manual_commit != source.manual_commit && (connects_anew || !self.in_transaction);
        if has_other_mode {
            self.manual = source.manual_commit;
        }
        if connects_anew {
            let backend = self.workspace.read(cx).backend.clone();
            self.handle = backend.session_of(self.journal(), source, cx, Self::on_event);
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
        cx.notify();
    }

    pub fn tell(&mut self, command: Command, user: User) {
        self.asker = Some(user);
        self.handle.send(command);
    }

    pub fn journal(&self) -> Entity<Journal> {
        self.handle.journal.clone()
    }

    pub fn cancel(&self) {
        self.handle.cancel();
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        if let Event::Transaction { open, .. } = &event {
            self.in_transaction = *open;
            // Other sessions only see the new structure after the commit.
            if !open && std::mem::take(&mut self.schema_changed) {
                let id = self.source.id;
                self.workspace.update(cx, |workspace, cx| workspace.refresh(id, cx));
            }
            cx.notify();
        }
        let Some(User { console, window }) = self.asker.clone() else { return };
        let Some(console) = console.upgrade() else {
            // Its console is closed, so nobody else would tell that the work is over.
            if matches!(event, Event::RunDone | Event::Applied(_) | Event::Exported(_) | Event::Weighed(_)) {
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
