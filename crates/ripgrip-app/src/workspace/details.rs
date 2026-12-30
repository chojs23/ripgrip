//! The columns and indexes of tables that come without them at first.
//!
//! In a large database, only the names of the tables are there at once, see [`Depth`](ripgrip_db::Depth). A table gets
//! the rest as soon as somebody looks at it: opens it in the explorer, writes its name in a console, or needs it for a
//! dialog.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    mem,
    sync::Arc,
};

use gpui_kit::{App, Context, Entity, Task};
use ripgrip_db::{Catalog, DbError, ErrorKind, Result, Schema, Table, Wanted, joined};
use tokio::sync::oneshot;
use uuid::Uuid;

use super::Workspace;
use crate::{
    action::Action,
    backend::Job,
    language::tr,
    tasks::{LongTask, Origin},
};

/// A schema and a table in it.
pub type TableName = (String, String);

/// With more tables than this, their whole schemas are loaded. A query with thousands of names takes longer.
const WHOLE: usize = 500;

#[derive(Default)]
pub(super) struct Details {
    /// Those that the next query has to load.
    asked: BTreeSet<TableName>,
    /// Those on their way. Dropping the task stops waiting.
    loading: Option<(BTreeSet<TableName>, Task<()>)>,
    /// With the tables that each of them still misses.
    waiting: Vec<(BTreeSet<TableName>, oneshot::Sender<Result<()>>)>,
    /// Shows that this takes a while.
    task: Option<Entity<LongTask>>,
    /// Why these could not be loaded. Nobody asks for them again until the user refreshes the data source, as every
    /// look at them would do so.
    failed: BTreeMap<TableName, String>,
}

impl Details {
    /// The next look at a table tries it again.
    pub(super) fn forget_errors(&mut self) {
        self.failed.clear();
    }

    fn is_known(&self, table: &TableName) -> bool {
        self.failed.contains_key(table) || self.loading.as_ref().is_some_and(|(tables, _)| tables.contains(table))
    }
}

impl Workspace {
    /// Asks for everything about these tables. This only sends a message, so that it can happen while something is
    /// drawn.
    pub fn look_closer(&self, source: Uuid, tables: BTreeSet<TableName>) {
        if !tables.is_empty() {
            let _ = self.looks.send((source, tables));
        }
    }

    /// Loads what the looks ask for.
    pub(super) fn follow_looks(&mut self, cx: &mut Context<Self>) {
        let Some(mut looks) = self.looks_to_follow.take() else { return };
        cx.spawn(async move |workspace, cx| {
            while let Some((source, tables)) = looks.recv().await {
                if workspace.update(cx, |workspace, cx| workspace.looked_at(source, tables, cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Many can look at the same table until it is there.
    fn looked_at(&mut self, id: Uuid, tables: BTreeSet<TableName>, cx: &mut Context<Self>) {
        if self.source(id).is_some_and(|source| source.joins) {
            for (origin, tables) in self.at_origins(tables) {
                self.looked_at(origin, tables, cx);
            }
            return;
        }
        let Some(state) = self.state(id) else { return };
        let mut tables = self.brief_among(id, tables);
        tables.retain(|table| !state.details.is_known(table));
        self.load_tables(id, tables, cx);
    }

    /// Where the tables of a data source that joins others really are.
    fn at_origins(&self, tables: BTreeSet<TableName>) -> HashMap<Uuid, BTreeSet<TableName>> {
        let mut found: HashMap<Uuid, BTreeSet<TableName>> = HashMap::new();
        for (schema, table) in tables {
            if let Some((origin, schema)) = joined::origin(self.structures(), &schema) {
                found.entry(origin.id).or_default().insert((schema, table));
            }
        }
        found
    }

    fn brief_among(&self, source: Uuid, tables: BTreeSet<TableName>) -> BTreeSet<TableName> {
        let brief = self.catalog(source).into_iter().flat_map(Catalog::brief_tables);
        let brief: HashSet<(&str, &str)> = brief.map(|(schema, table)| (&*schema.name, &*table.name)).collect();
        tables.into_iter().filter(|(schema, table)| brief.contains(&(schema, table))).collect()
    }

    /// All tables of these schemas that have no columns yet.
    pub fn brief_tables(&self, source: Uuid, is_wanted: impl Fn(&Schema, &Table) -> bool) -> BTreeSet<TableName> {
        let brief = self.catalog(source).into_iter().flat_map(Catalog::brief_tables);
        let wanted = brief.filter(|(schema, table)| is_wanted(schema, table));
        wanted.map(|(schema, table)| (schema.name.clone(), table.name.clone())).collect()
    }

    /// Why a table still has no columns, if that is for good.
    pub fn missing_details(&self, source: Uuid, schema: &str, table: &str) -> Option<&str> {
        let failed = &self.state(source)?.details.failed;
        failed.get(&(schema.to_owned(), table.to_owned())).map(String::as_str)
    }

    /// For somebody who cannot go on without the columns of these tables. `None` if they are there, or if there are no
    /// such tables.
    pub fn wait_for_tables(
        &mut self,
        source: Uuid,
        tables: BTreeSet<TableName>,
        cx: &mut Context<Self>,
    ) -> Option<Job<Result<()>>> {
        let mut missing = self.brief_among(source, tables);
        if missing.is_empty() {
            return None;
        }
        let (sender, receiver) = oneshot::channel();
        let details = &mut self.states.get_mut(&source)?.details;
        details.waiting.push((missing.clone(), sender));
        details.failed.retain(|table, _| !missing.contains(table));
        missing.retain(|table| !details.is_known(table));
        self.load_tables(source, missing, cx);
        Some(receiver)
    }

    /// Loads these tables again, or for the first time.
    pub fn load_tables(&mut self, source: Uuid, tables: BTreeSet<TableName>, cx: &mut Context<Self>) {
        let Some(state) = self.states.get_mut(&source) else { return };
        let details = &mut state.details;
        details.asked.extend(tables);
        if details.loading.is_none() {
            self.load_asked(source, cx);
        }
    }

    fn load_asked(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some((source, state)) = self.source(id).cloned().zip(self.states.get_mut(&id)) else { return };
        let asked = mem::take(&mut state.details.asked);
        if asked.is_empty() {
            return;
        }
        let (schemas, tables) = asked.iter().cloned().unzip();
        let are_many = asked.len() > WHOLE;
        let wanted = Wanted { only: Some(schemas), tables: (!are_many).then_some(tables), ..Wanted::default() };
        state.details.task = are_many.then(|| {
            let workspace = cx.weak_entity();
            let stop = move |cx: &mut App| {
                let stopped = Err(DbError::new(ErrorKind::Cancelled, tr!("Stopped")));
                let _ = workspace.update(cx, |workspace, cx| workspace.tables_loaded(id, stopped, cx));
            };
            LongTask::start(tr!("Loading the structure of {name}", name = source.title()), Origin::App, stop, cx)
        });
        let backend = self.backend.clone();
        let loading = cx.spawn(async move |workspace, cx| {
            if let Ok(result) = backend.introspect(&source, wanted).await {
                let _ = workspace.update(cx, |workspace, cx| workspace.tables_loaded(id, result, cx));
            }
        });
        state.details.loading = Some((asked, loading));
    }

    fn tables_loaded(&mut self, id: Uuid, result: Result<Catalog>, cx: &mut Context<Self>) {
        let keys = self.source(id).map(|source| self.store.notes_of(source).unwrap_or_default());
        let Some(state) = self.states.get_mut(&id) else { return };
        let Some((asked, _)) = state.details.loading.take() else { return };
        if let Some(task) = state.details.task.take() {
            LongTask::end(&task, result.as_ref().err().map(|error| error.message.as_str()), cx);
        }
        let answer = result.map(|loaded| {
            let Some(known) = &state.catalog else { return };
            let mut catalog = Catalog::clone(known);
            catalog.replace_tables(&asked, loaded);
            catalog.set_virtual_keys(&keys.unwrap_or_default());
            state.catalog = Some(Arc::new(catalog));
        });
        for (mut missing, waiting) in mem::take(&mut state.details.waiting) {
            let before = missing.len();
            missing.retain(|table| !asked.contains(table));
            if missing.is_empty() || answer.is_err() && missing.len() < before {
                let _ = waiting.send(answer.clone());
            } else {
                state.details.waiting.push((missing, waiting));
            }
        }
        if let Err(error) = &answer {
            state.details.failed.extend(asked.into_iter().map(|table| (table, error.message.clone())));
            if error.kind != ErrorKind::Cancelled {
                cx.emit(Action::question(id, error).unwrap_or_else(|| Action::error(error.message.clone())));
            }
        }
        self.sources_changed();
        cx.notify();
        self.load_asked(id, cx);
    }

    /// Loads everything about a large schema, from now on.
    pub fn load_whole_schema(&mut self, source: Uuid, schema: &str, cx: &mut Context<Self>) {
        self.states.entry(source).or_default().whole.insert(schema.to_owned());
        self.refresh_schemas(source, BTreeSet::from([schema.to_owned()]), cx);
    }
}
