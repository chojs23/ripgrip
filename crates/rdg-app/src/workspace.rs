//! The data sources and everything known about them, shared by all panels.

use std::collections::HashMap;

use gpui_kit::{Context, EventEmitter, Task};
use rdg_db::{Catalog, Console, DataSource, DbError, ErrorKind, Result, Store, Table};
use uuid::Uuid;

use crate::{action::Action, backend::Backend};

/// Panels observe this. It notifies them when a source, its structure or its list
/// of consoles changes.
pub struct Workspace {
    pub store: Store,
    pub backend: Backend,
    sources: Vec<DataSource>,
    states: HashMap<Uuid, SourceState>,
}

/// What is known about a data source besides its settings.
#[derive(Default)]
pub struct SourceState {
    pub catalog: Option<Catalog>,
    pub error: Option<String>,
    pub consoles: Vec<Console>,
    /// Dropping this stops waiting, so a newer refresh replaces an older one.
    loading: Option<Task<()>>,
}

impl SourceState {
    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }
}

/// The structure of this data source is there for the first time.
pub struct FirstLoaded(pub Uuid);

impl EventEmitter<Action> for Workspace {}
impl EventEmitter<FirstLoaded> for Workspace {}

impl Workspace {
    /// Reads the saved data sources. An error is returned next to the workspace, as
    /// the app still has to start.
    pub fn open(store: Store, backend: Backend) -> (Self, Option<DbError>) {
        let (sources, error) = match store.load_sources() {
            Ok(sources) => (sources, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        let mut workspace = Self { store, backend, sources, states: HashMap::new() };
        let mut errors = error.into_iter().collect::<Vec<_>>();
        for id in workspace.sources.iter().map(|s| s.id).collect::<Vec<_>>() {
            errors.extend(workspace.load_consoles(id).err());
        }
        (workspace, errors.into_iter().next())
    }

    pub fn sources(&self) -> &[DataSource] {
        &self.sources
    }

    pub fn source(&self, id: Uuid) -> Option<&DataSource> {
        self.sources.iter().find(|s| s.id == id)
    }

    pub fn state(&self, id: Uuid) -> Option<&SourceState> {
        self.states.get(&id)
    }

    pub fn catalog(&self, source: Uuid) -> Option<&Catalog> {
        self.states.get(&source)?.catalog.as_ref()
    }

    pub fn table(&self, source: Uuid, schema: &str, table: &str) -> Option<&Table> {
        self.catalog(source)?.schemas.iter().find(|s| s.name == schema)?.tables.iter().find(|t| t.name == table)
    }

    /// Adds the source, or replaces the one with the same id.
    pub fn put(&mut self, source: DataSource, password: Option<String>, cx: &mut Context<Self>) -> Result<()> {
        let old = self.sources.iter_mut().find(|s| s.id == source.id);
        let moved = old.as_ref().is_some_and(|old| old.save_password != source.save_password);
        match old {
            Some(old) => *old = source.clone(),
            None => self.sources.push(source.clone()),
        }
        cx.notify();
        self.store.save_sources(&self.sources)?;
        match password {
            _ if source.engine.is_file() => Ok(()),
            Some(password) => self.backend.set_password(&source, &password),
            None if moved => self.backend.move_password(&source),
            None => Ok(()),
        }
    }

    pub fn remove(&mut self, id: Uuid, cx: &mut Context<Self>) -> Result<()> {
        let forgotten = match self.source(id).filter(|s| !s.engine.is_file()) {
            Some(source) => self.backend.forget_password(source),
            None => Ok(()),
        };
        let forgotten = self.store.forget_history(id).and(forgotten);
        self.sources.retain(|s| s.id != id);
        self.states.remove(&id);
        cx.notify();
        self.store.save_sources(&self.sources).and(forgotten)
    }

    /// Connects and loads the structure in the background.
    pub fn refresh(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(source) = self.source(id) else { return };
        let job = self.backend.introspect(source);
        let state = self.states.entry(id).or_default();
        state.error = None;
        state.loading = Some(cx.spawn(async move |workspace, cx| {
            if let Ok(result) = job.await {
                let _ = workspace.update(cx, |workspace, cx| workspace.loaded(id, result, cx));
            }
        }));
        cx.notify();
    }

    /// Loads the structure unless it is there or on its way.
    pub fn ensure_loaded(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if self.states.get(&id).is_none_or(|s| s.catalog.is_none() && !s.is_loading()) {
            self.refresh(id, cx);
        }
    }

    fn loaded(&mut self, id: Uuid, result: Result<Catalog>, cx: &mut Context<Self>) {
        let Some(state) = self.states.get_mut(&id) else { return };
        state.loading = None;
        match result {
            Ok(catalog) => {
                if state.catalog.replace(catalog).is_none() {
                    cx.emit(FirstLoaded(id));
                }
            }
            Err(error) => {
                if error.kind == ErrorKind::Auth {
                    cx.emit(Action::AskPassword(id));
                }
                state.error = Some(error.message);
            }
        }
        cx.notify();
    }

    fn load_consoles(&mut self, source: Uuid) -> Result<()> {
        self.states.entry(source).or_default().consoles = self.store.consoles(source)?;
        Ok(())
    }

    pub fn new_console(&mut self, source: Uuid, cx: &mut Context<Self>) -> Result<Console> {
        let console = self.store.new_console(source)?;
        cx.notify();
        self.load_consoles(source)?;
        Ok(console)
    }

    pub fn delete_console(&mut self, console: &Console, cx: &mut Context<Self>) -> Result<()> {
        let deleted = self.store.delete_console(console);
        cx.notify();
        self.load_consoles(console.source).and(deleted)
    }
}
