//! What can be open in a tab of the main window.

use gpui_kit::{
    AnyElement, App, Context, Entity, EntityId, Focusable as _, Hsla, SharedString, Subscription, Window,
    assets::IconName, prelude::*,
};
use ripgrip_db::{DataSource, SavedTab, TabContent, diagram::Scope};

use crate::{
    app::waiting::WaitingTab,
    channels_tab::ChannelsTab,
    checkup_tab::CheckupTab,
    compare_results_tab::CompareResultsTab,
    compare_rows_tab::CompareRowsTab,
    compare_tab::CompareTab,
    console::ConsoleTab,
    console_view::ConsoleView,
    csv_tab::CsvTab,
    data_search_tab::DataSearchTab,
    ddl_tab::DdlTab,
    debug_tab::DebugTab,
    diagram_tab::DiagramTab,
    editor::SqlEditor,
    journal::Journal,
    language::tr,
    memory_tab::MemoryTab,
    output::Output,
    redis_tab::RedisTab,
    result_tab::ResultTab,
    results::ResultView,
    status_tab::StatusTab,
    table_tab::TableTab,
    theme::{self, Palette},
    undo_tab::UndoTab,
    workspace::Workspace,
};

#[derive(Clone)]
pub enum Tab {
    Console(Entity<ConsoleView>),
    Table(Entity<TableTab>),
    Csv(Entity<CsvTab>),
    /// A result that was taken out of its console.
    Result(Entity<ResultTab>),
    Ddl(Entity<DdlTab>),
    Compare(Entity<CompareTab>),
    CompareRows(Entity<CompareRowsTab>),
    CompareResults(Entity<CompareResultsTab>),
    Undo(Entity<UndoTab>),
    Search(Entity<DataSearchTab>),
    Diagram(Entity<DiagramTab>),
    Redis(Entity<RedisTab>),
    Channels(Entity<ChannelsTab>),
    Debug(Entity<DebugTab>),
    Status(Entity<StatusTab>),
    Checkup(Entity<CheckupTab>),
    Memory(Entity<MemoryTab>),
    /// Becomes one of the others when the user looks at it.
    Waiting(Entity<WaitingTab>),
}

/// Does the same with every kind of tab.
macro_rules! with_view {
    ($tab:expr, $view:ident => $result:expr) => {
        match $tab {
            Tab::Console($view) => $result,
            Tab::Table($view) => $result,
            Tab::Csv($view) => $result,
            Tab::Result($view) => $result,
            Tab::Ddl($view) => $result,
            Tab::Compare($view) => $result,
            Tab::CompareRows($view) => $result,
            Tab::CompareResults($view) => $result,
            Tab::Undo($view) => $result,
            Tab::Search($view) => $result,
            Tab::Diagram($view) => $result,
            Tab::Redis($view) => $result,
            Tab::Channels($view) => $result,
            Tab::Debug($view) => $result,
            Tab::Status($view) => $result,
            Tab::Checkup($view) => $result,
            Tab::Memory($view) => $result,
            Tab::Waiting($view) => $result,
        }
    };
}

impl Tab {
    pub fn id(&self) -> EntityId {
        with_view!(self, view => view.entity_id())
    }

    /// The console or the file that it shows, which another tab can show as well.
    pub fn console(&self, cx: &App) -> Option<Entity<ConsoleTab>> {
        match self {
            Tab::Console(tab) => Some(tab.read(cx).console.clone()),
            _ => None,
        }
    }

    /// Whether this is the tab with that id, or shows the console with it.
    pub fn is_about(&self, id: EntityId, cx: &App) -> bool {
        self.id() == id || self.console(cx).is_some_and(|console| console.entity_id() == id)
    }

    pub fn view(&self) -> AnyElement {
        with_view!(self, view => view.clone().into_any_element())
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Tab::Console(tab) = self {
            tab.clone().update(cx, |tab, cx| tab.enter(cx));
        }
        with_view!(self, view => view.focus_handle(cx)).focus(window, cx);
    }

    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        with_view!(self, view => view.focus_handle(cx)).contains_focused(window, cx)
    }

    pub fn source<'a>(&self, cx: &'a App) -> &'a DataSource {
        match self {
            Tab::Console(tab) => tab.read(cx).console.read(cx).source(),
            Tab::Table(tab) => &tab.read(cx).source,
            Tab::Csv(tab) => &tab.read(cx).source,
            Tab::Result(tab) => &tab.read(cx).source,
            Tab::Ddl(tab) => &tab.read(cx).source,
            Tab::Compare(tab) => &tab.read(cx).source,
            Tab::CompareRows(tab) => &tab.read(cx).source,
            Tab::CompareResults(tab) => &tab.read(cx).source,
            Tab::Undo(tab) => &tab.read(cx).source,
            Tab::Search(tab) => &tab.read(cx).source,
            Tab::Diagram(tab) => &tab.read(cx).source,
            Tab::Redis(tab) => &tab.read(cx).source,
            Tab::Channels(tab) => &tab.read(cx).source,
            Tab::Debug(tab) => &tab.read(cx).source,
            Tab::Status(tab) => &tab.read(cx).source,
            Tab::Checkup(tab) => &tab.read(cx).source,
            Tab::Memory(tab) => &tab.read(cx).source,
            Tab::Waiting(tab) => tab.read(cx).source(),
        }
    }

    /// Why closing this tab would lose something.
    pub fn unsaved(&self, cx: &App) -> Option<String> {
        match self {
            Tab::Console(tab) => tab.read(cx).console.read(cx).unsaved(cx),
            Tab::Table(tab) => tab.read(cx).unsaved(cx),
            Tab::Csv(tab) => tab.read(cx).unsaved(cx),
            Tab::Result(tab) => tab.read(cx).unsaved(cx),
            Tab::Redis(tab) => tab.read(cx).unsaved(cx),
            Tab::Ddl(tab) => tab.read(cx).unsaved(),
            // Differences and rows can be found again at any time, and a routine can be started
            // again. Messages are gone, but they are not the work of the user.
            Tab::Compare(_)
            | Tab::CompareRows(_)
            | Tab::CompareResults(_)
            | Tab::Undo(_)
            | Tab::Search(_)
            | Tab::Diagram(_)
            | Tab::Channels(_)
            | Tab::Debug(_)
            | Tab::Status(_)
            | Tab::Checkup(_)
            | Tab::Memory(_)
            | Tab::Waiting(_) => None,
        }
    }

    /// Whether it waits for a query that is not done yet.
    pub fn is_busy(&self, cx: &App) -> bool {
        match self {
            Tab::Console(tab) => tab.read(cx).console.read(cx).is_running(),
            Tab::Table(tab) => tab.read(cx).is_busy(),
            Tab::Result(tab) => tab.read(cx).is_busy(),
            Tab::Debug(tab) => tab.read(cx).is_running(),
            _ => false,
        }
    }

    /// Whether another window can show it: again from what is saved, or with the same rows.
    pub fn can_change_window(&self, cx: &App) -> bool {
        matches!(self, Tab::Result(_)) || self.saved(cx).is_some()
    }

    /// Why taking this tab to another window would lose something. Text goes along, and so do the edits of a result.
    pub fn lost_by_moving(&self, cx: &App) -> Option<String> {
        match self {
            Tab::Result(_) => None,
            Tab::Console(tab) if tab.read(cx).console.read(cx).loses_only_text(cx) => None,
            _ => self.unsaved(cx),
        }
    }

    /// What it takes to open the tab again. `None` for those that start with a choice.
    pub fn saved(&self, cx: &App) -> Option<SavedTab> {
        let content = match self {
            Tab::Console(tab) => return Some(tab.read(cx).console.read(cx).to_save()),
            Tab::Table(tab) => tab.read(cx).content(),
            Tab::Csv(tab) => tab.read(cx).content(),
            Tab::Ddl(tab) => TabContent::Ddl(tab.read(cx).object.clone()),
            Tab::Diagram(tab) => TabContent::Diagram(tab.read(cx).scope.clone()),
            Tab::Redis(_) => TabContent::Keys,
            Tab::Channels(_) => TabContent::Channels,
            Tab::Status(_) => TabContent::Status,
            Tab::Checkup(_) => TabContent::Checkup,
            Tab::Waiting(tab) => return Some(tab.read(cx).saved.clone()),
            // Nobody wants a server to be measured because the app starts.
            Tab::Memory(_) => return None,
            Tab::Result(tab) => {
                let (schema, name) = tab.read(cx).view.clone()?;
                TabContent::VirtualView { schema, name }
            }
            Tab::Compare(_)
            | Tab::CompareRows(_)
            | Tab::CompareResults(_)
            | Tab::Undo(_)
            | Tab::Search(_)
            | Tab::Debug(_) => return None,
        };
        Some(SavedTab::new(self.source(cx), content))
    }

    /// The names of the tab, from the shortest to the full one. The bar shows the first that no
    /// other tab has.
    pub fn names(&self, cx: &App) -> [String; 4] {
        let source = self.source(cx);
        match (self, self.saved(cx)) {
            (_, Some(saved)) => names(&saved.content, source),
            (Tab::Result(tab), None) => with_source(tab.read(cx).title(), source),
            (Tab::Compare(tab), None) => with_source(tab.read(cx).title(), source),
            (Tab::CompareRows(tab), None) => with_source(tab.read(cx).title(), source),
            (Tab::CompareResults(tab), None) => with_source(tab.read(cx).title(), source),
            (Tab::Undo(tab), None) => with_source(tab.read(cx).title(), source),
            (Tab::Search(tab), None) => with_source(tab.read(cx).title(), source),
            (Tab::Debug(tab), None) => with_source(tab.read(cx).title(), source),
            (Tab::Memory(tab), None) => with_source(tab.read(cx).title(), source),
            (_, None) => with_source(String::new(), source),
        }
    }

    pub fn is_unsaved_file(&self, cx: &App) -> bool {
        match self {
            Tab::Csv(tab) => tab.read(cx).has_changes(cx),
            _ => self.console(cx).is_some_and(|console| console.read(cx).is_unsaved_file()),
        }
    }

    pub fn icon(&self, cx: &App) -> IconName {
        match self {
            Tab::Result(tab) if tab.read(cx).view.is_none() => IconName::Sheet,
            Tab::Search(_) => IconName::DatabaseSearch,
            Tab::Debug(_) => IconName::Bug,
            Tab::Undo(_) => IconName::Undo2,
            Tab::Memory(_) => IconName::MemoryStick,
            _ => self.saved(cx).map_or(IconName::GitCompare, |saved| icon(&saved.content)),
        }
    }

    pub fn editor(&self, cx: &App) -> Option<Entity<SqlEditor>> {
        match self {
            Tab::Console(tab) => Some(tab.read(cx).editor.clone()),
            Tab::Ddl(tab) => Some(tab.read(cx).editor.clone()),
            _ => None,
        }
    }

    /// What it has in the output panel besides its journal.
    pub fn output(&self, cx: &App) -> Option<Entity<Output>> {
        match self {
            Tab::Console(tab) => Some(tab.read(cx).console.read(cx).output.clone()),
            Tab::Debug(tab) => Some(tab.read(cx).output.clone()),
            _ => None,
        }
    }

    /// The results of queries in it, with their names.
    pub fn results(&self, cx: &App) -> Vec<(SharedString, Entity<ResultView>)> {
        if let Tab::Result(tab) = self {
            let tab = tab.read(cx);
            return vec![(tab.title().into(), tab.result.clone())];
        }
        let mut results = self.output(cx).map(|output| output.read(cx).named_results(cx)).unwrap_or_default();
        if let Some(console) = self.console(cx) {
            let below = console.read(cx).results_below(None, cx);
            results.extend(below.into_iter().map(|result| (result.read(cx).title.clone().into(), result)));
        }
        results
    }

    /// The result that the user works in, or else the one that they see.
    pub fn result_in_use(&self, window: &Window, cx: &App) -> Option<Entity<ResultView>> {
        let mut shown = self.console(cx).map(|tab| tab.read(cx).results_below(None, cx)).unwrap_or_default();
        shown.extend(self.output(cx).and_then(|output| output.read(cx).shown_result().cloned()));
        let has_focus = |result: &&Entity<ResultView>| result.read(cx).shown(cx).read(cx).contains_focus(window, cx);
        shown.iter().find(has_focus).or(shown.last()).cloned()
    }

    /// Leaves a result to another owner. Returns `false` if a statement still runs for it.
    pub fn give_away(&self, result: &Entity<ResultView>, cx: &mut App) -> bool {
        if let Some(console) = self.console(cx) {
            return console.update(cx, |console, cx| console.give_away(result, cx));
        }
        if let Some(output) = self.output(cx) {
            output.update(cx, |output, cx| output.give_away(result.entity_id(), cx));
        }
        true
    }

    /// What its session has done, if it has one of its own.
    pub fn journal(&self, cx: &App) -> Option<Entity<Journal>> {
        match self {
            Tab::Console(tab) => Some(tab.read(cx).console.read(cx).journal(cx)),
            Tab::Table(tab) => Some(tab.read(cx).journal()),
            Tab::Result(tab) => Some(tab.read(cx).journal()),
            Tab::Redis(tab) => Some(tab.read(cx).journal()),
            Tab::Channels(tab) => Some(tab.read(cx).journal()),
            Tab::Status(tab) => Some(tab.read(cx).journal()),
            Tab::Checkup(tab) => Some(tab.read(cx).journal()),
            Tab::Memory(tab) => Some(tab.read(cx).journal()),
            Tab::Search(tab) => tab.read(cx).journal.clone(),
            Tab::Debug(tab) => Some(tab.read(cx).journal.clone()),
            Tab::Csv(_)
            | Tab::Ddl(_)
            | Tab::Compare(_)
            | Tab::CompareRows(_)
            | Tab::CompareResults(_)
            | Tab::Undo(_)
            | Tab::Diagram(_)
            | Tab::Waiting(_) => None,
        }
    }

    /// Where the caret is, if the tab has a text.
    pub fn caret(&self, cx: &App) -> Option<usize> {
        Some(self.editor(cx)?.read(cx).caret(cx))
    }

    pub fn set_caret(&self, caret: usize, cx: &mut App) {
        if let Some(editor) = self.editor(cx) {
            editor.update(cx, |editor, cx| editor.set_caret(caret, cx));
        }
    }

    /// Draws a view again whenever something changes in the tab.
    pub fn on_change<T: 'static>(&self, cx: &mut Context<T>) -> Vec<Subscription> {
        let mut changes = vec![with_view!(self, view => cx.observe(view, |_, _, cx| cx.notify()))];
        changes.extend(self.editor(cx).map(|editor| cx.observe(&editor, |_, _, cx| cx.notify())));
        changes
    }

    pub fn tint(&self, workspace: &Workspace, colors: &Palette, cx: &App) -> Hsla {
        // The user may have chosen another colour since the tab was opened.
        let source = workspace.source(self.source(cx).id);
        source.and_then(|source| source.color).map_or(colors.text_muted, theme::source_color)
    }
}

pub fn icon(content: &TabContent) -> IconName {
    match content {
        TabContent::Console(_) => IconName::SquareTerminal,
        TabContent::File(_) => IconName::FileText,
        TabContent::Csv { .. } => IconName::FileSpreadsheet,
        TabContent::Table { .. } => IconName::Table,
        TabContent::VirtualView { .. } => IconName::ScanEye,
        TabContent::Ddl(_) => IconName::FileCode,
        TabContent::Diagram(_) => IconName::Workflow,
        TabContent::Keys => IconName::KeyRound,
        TabContent::Channels => IconName::Radio,
        TabContent::Status => IconName::Activity,
        TabContent::Checkup => IconName::ListChecks,
    }
}

pub fn names(content: &TabContent, source: &DataSource) -> [String; 4] {
    let in_schema = |schema: &str, name: &str, what: &str| {
        let (short, long) = (format!("{name}{what}"), format!("{schema}.{name}{what}"));
        let [short, with_source, ..] = with_source(short, source);
        let full = format!("{long} [{}]", source.title());
        [short, long, with_source, full]
    };
    match content {
        TabContent::Console(name) => with_source(name.clone(), source),
        TabContent::File(path) | TabContent::Csv { path, .. } => {
            let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
            let folder = path.parent().and_then(|folder| folder.file_name());
            let long = folder.map_or(name.clone(), |folder| format!("{}/{name}", folder.to_string_lossy()));
            let full = path.to_string_lossy().into_owned();
            [name, long, full.clone(), full]
        }
        TabContent::Table { schema, table: name, .. } | TabContent::VirtualView { schema, name } => {
            in_schema(schema, name, "")
        }
        TabContent::Ddl(object) => in_schema(&object.schema, &object.name, " DDL"),
        TabContent::Diagram(Scope::Table { schema, table }) => {
            in_schema(schema, table, "").map(|title| tr!("{name} Diagram", name = title))
        }
        TabContent::Diagram(Scope::Schema(schema)) => with_source(tr!("{name} Diagram", name = schema), source),
        TabContent::Keys => with_source(format!("db{}", source.database_number()), source),
        TabContent::Channels => with_source(tr!("{name} Channels", name = source.title()), source),
        TabContent::Status => with_source(tr!("{name} Status", name = source.title()), source),
        TabContent::Checkup => with_source(tr!("{name} Check", name = source.title()), source),
    }
}

fn with_source(name: String, source: &DataSource) -> [String; 4] {
    let long = format!("{name} [{}]", source.title());
    [name, long.clone(), long.clone(), long]
}

/// The title for each of the tabs: short, but not the same for two things.
pub fn titles(tabs: &[&Tab], cx: &App) -> Vec<SharedString> {
    let names: Vec<[String; 4]> = tabs.iter().map(|tab| tab.names(cx)).collect();
    let unique = |own: usize, length: usize| {
        let mut others = names.iter().enumerate().filter(|(index, _)| *index != own);
        // Both sides of a split can show the same.
        others.all(|(_, other)| other[length] != names[own][length] || other[3] == names[own][3])
    };
    let shortest = |own: usize| (0..3).find(|length| unique(own, *length)).unwrap_or(3);
    (0..names.len()).map(|own| names[own][shortest(own)].clone().into()).collect()
}
