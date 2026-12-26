//! The SQL that creates an object, to read and to copy.

use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, Task, Window,
    assets::IconName,
    component::v_flex,
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{DataSource, DbObject, Result};

use crate::{
    action::Action,
    editor::SqlEditor,
    language::tr,
    theme::palette,
    widgets::{error_bar, icon_button, small_text, spinner, toolbar},
    workspace::Workspace,
};

pub struct DdlTab {
    pub source: DataSource,
    pub object: DbObject,
    workspace: Entity<Workspace>,
    pub editor: Entity<SqlEditor>,
    /// The line to select once the text is there.
    pub column: Option<String>,
    /// The editor shows a definition, though maybe an old one.
    has_text: bool,
    error: Option<String>,
    /// Dropping this stops waiting, so a reload replaces an older one.
    loading: Option<Task<()>>,
}

impl EventEmitter<Action> for DdlTab {}

impl Focusable for DdlTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl DdlTab {
    pub fn new(
        workspace: &Entity<Workspace>,
        source: DataSource,
        object: DbObject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = cx.new(|cx| SqlEditor::viewer(source.id, source.engine, workspace, window, cx));
        // Other tables are named in here too, and can be followed.
        cx.subscribe(&editor, |_, _, action: &Action, cx| cx.emit(action.clone())).detach();
        let workspace = workspace.clone();
        let mut tab =
            Self { source, object, workspace, editor, column: None, has_text: false, error: None, loading: None };
        tab.load(None, window, cx);
        tab
    }

    pub fn load(&mut self, column: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.column = column;
        let workspace = self.workspace.read(cx);
        // The settings may have changed since the tab was opened.
        if let Some(source) = workspace.source(self.source.id) {
            self.source = source.clone();
        }
        let job = workspace.backend.ddl(&self.source, &self.object);
        self.loading = Some(cx.spawn_in(window, async move |tab, cx| {
            if let Ok(result) = job.await {
                let _ = tab.update_in(cx, |tab, window, cx| tab.loaded(result, window, cx));
            }
        }));
        cx.notify();
    }

    fn loaded(&mut self, result: Result<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.loading = None;
        self.error = None;
        match result {
            Ok(ddl) => {
                let column = self.column.take();
                self.editor.update(cx, |editor, cx| {
                    editor.set_text(ddl, window, cx);
                    if let Some(column) = column {
                        editor.select_column(&column, cx);
                    }
                });
                self.has_text = true;
            }
            Err(error) => {
                if let Some(secret) = error.missing_secret() {
                    cx.emit(Action::AskPassword(self.source.id, secret));
                }
                self.error = Some(error.message);
            }
        }
        cx.notify();
    }
}

impl Render for DdlTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let reload = icon_button(IconName::RefreshCw, tr!("Reload"), true, cx)
            .on_click(cx.listener(|tab, _, window, cx| tab.load(None, window, cx)));
        let copy = icon_button(IconName::Copy, tr!("Copy All"), self.has_text, cx)
            .on_click(cx.listener(|tab, _, _, cx| cx.emit(Action::Copy(tab.editor.read(cx).text(cx)))));
        let bar = toolbar(cx)
            .child(reload)
            .child(copy)
            .when(self.loading.is_some(), |bar| bar.child(spinner(cx)))
            .child(div().flex_1())
            .child(small_text(self.source.title(), colors.text_muted));
        let error = self.error.clone().map(|error| error_bar(error, cx));
        v_flex()
            .size_full()
            .child(bar)
            .children(error)
            .child(div().flex_1().min_h_0().w_full().child(self.editor.clone()))
    }
}
