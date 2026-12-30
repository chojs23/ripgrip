//! The SQL that creates an object, to read, to copy, and for some objects to change.

use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, Task, Window,
    assets::IconName,
    component::v_flex,
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{
    DataSource, DbError, DbObject, Result,
    redefine::{Redefined, can_redefine, changed_statements},
};

use crate::{
    action::Action,
    concerns::agree,
    editor::{Changed, SqlEditor},
    language::{self, tr},
    outdated_dialog::ask_whose_definition,
    theme::palette,
    widgets::{
        Question, ask, error_bar, icon_button, small_text, spinner, tinted_icon_button, toolbar, toolbar_separator,
    },
    workspace::Workspace,
};

pub struct DdlTab {
    pub source: DataSource,
    pub object: DbObject,
    workspace: Entity<Workspace>,
    pub editor: Entity<SqlEditor>,
    /// The line to select once the text is there.
    pub column: Option<String>,
    /// The definition that the editor began with, though maybe an old one.
    known: Option<String>,
    /// The user has changed the text.
    is_changed: bool,
    error: Option<String>,
    /// Dropping this stops waiting, so a reload replaces an older one.
    waiting: Option<Task<()>>,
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
        let editor =
            cx.new(|cx| SqlEditor::viewer(source.id, source.engine, workspace, window, cx).with_vim(window, cx));
        // Other tables are named in here too, and can be followed.
        cx.subscribe(&editor, |_, _, action: &Action, cx| cx.emit(action.clone())).detach();
        cx.subscribe(&editor, |tab, editor, _: &Changed, cx| {
            tab.is_changed = tab.known.as_ref().is_some_and(|known| *known != editor.read(cx).text(cx));
            cx.notify();
        })
        .detach();
        let mut tab = Self {
            source,
            object,
            workspace: workspace.clone(),
            editor,
            column: None,
            known: None,
            is_changed: false,
            error: None,
            waiting: None,
        };
        tab.load(None, window, cx);
        tab
    }

    /// Why closing this tab would lose something.
    pub fn unsaved(&self) -> Option<String> {
        self.is_changed.then(|| tr!("{name}: the new definition is not submitted.", name = self.object.name))
    }

    fn can_change(&self) -> bool {
        !self.source.read_only && can_redefine(self.source.engine, &self.object.kind)
    }

    /// Loads the definition again, unless the user is changing it.
    pub fn follow(&mut self, column: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_changed {
            self.load(column, window, cx);
        } else if let Some(column) = column {
            self.editor.update(cx, |editor, cx| editor.select_column(&column, cx));
        }
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_changed {
            return self.load(None, window, cx);
        }
        let message = tr!("Your changes are not saved.").into();
        let question = Question { title: tr!("Discard Changes"), message, button: tr!("Discard") };
        let tab = cx.weak_entity();
        ask(question, window, cx, move |window, cx| {
            let _ = tab.update(cx, |tab, cx| tab.load(None, window, cx));
        });
    }

    fn load(&mut self, column: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.column = column;
        let workspace = self.workspace.read(cx);
        // The settings may have changed since the tab was opened.
        if let Some(source) = workspace.source(self.source.id) {
            self.source = source.clone();
        }
        let job = workspace.backend.ddl(&self.source, &self.object);
        self.wait(job, window, cx, Self::loaded);
    }

    /// The text cannot change meanwhile, as the answer is about this one.
    fn wait<T: 'static>(
        &mut self,
        job: impl Future<Output = std::result::Result<Result<T>, impl Sized>> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<T>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.editor.update(cx, |editor, cx| editor.set_read_only(true, cx));
        self.waiting = Some(cx.spawn_in(window, async move |tab, cx| {
            let Ok(result) = job.await else { return };
            let _ = tab.update_in(cx, |tab, window, cx| {
                (tab.waiting, tab.error) = (None, None);
                then(tab, result, window, cx);
                let is_locked = tab.waiting.is_some() || tab.known.is_none() || !tab.can_change();
                tab.editor.update(cx, |editor, cx| editor.set_read_only(is_locked, cx));
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn loaded(&mut self, result: Result<String>, window: &mut Window, cx: &mut Context<Self>) {
        match result {
            Ok(ddl) => self.show(ddl, window, cx),
            Err(error) => self.failed(error, cx),
        }
    }

    fn show(&mut self, ddl: String, window: &mut Window, cx: &mut Context<Self>) {
        let column = self.column.take();
        self.editor.update(cx, |editor, cx| {
            let caret = editor.caret(cx);
            editor.set_text(ddl.clone(), window, cx);
            match column {
                Some(column) => editor.select_column(&column, cx),
                None => editor.set_caret(caret, cx),
            }
        });
        (self.known, self.is_changed) = (Some(ddl), false);
    }

    fn failed(&mut self, error: DbError, cx: &mut Context<Self>) {
        if let Some(question) = Action::question(self.source.id, &error) {
            cx.emit(question);
        }
        if let Some(place) = error.position {
            self.editor.update(cx, |editor, cx| editor.show_error(place, &error.message, cx));
        }
        self.error = Some(error.message);
    }

    fn revert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(known) = self.known.clone() {
            self.error = None;
            self.show(known, window, cx);
            cx.notify();
        }
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(known) = self.known.as_ref().filter(|_| self.is_changed && self.waiting.is_none()) else { return };
        let statements = changed_statements(self.source.engine, known, &self.editor.read(cx).text(cx));
        let source = self.source.clone();
        agree(self, &statements, &source, window, cx, |tab, window, cx| tab.redefine(false, window, cx));
    }

    fn redefine(&mut self, overwrite: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(known) = self.known.clone() else { return };
        let text = self.editor.read(cx).text(cx);
        let backend = &self.workspace.read(cx).backend;
        let job = backend.redefine(&self.source, &self.object, [known, text.clone()], overwrite);
        self.wait(job, window, cx, move |tab, result, window, cx| match result {
            Ok(Redefined::Done(note)) => {
                // The app lets all tabs with this object load it again.
                (tab.known, tab.is_changed) = (Some(text), false);
                cx.emit(Action::Redefined { source: tab.source.id, object: tab.object.clone(), note });
            }
            Ok(Redefined::Outdated(now)) => tab.ask_whose(now, text, window, cx),
            Err(error) => tab.failed(error, cx),
        });
    }

    fn ask_whose(&mut self, now: String, own: String, window: &mut Window, cx: &mut Context<Self>) {
        let (tab, texts) = (cx.weak_entity(), [now.clone(), own]);
        let dialect = self.source.engine.dialect();
        ask_whose_definition(&self.object.name, texts, dialect, window, cx, move |keeps_mine, window, cx| {
            let _ = tab.update(cx, |tab, cx| match keeps_mine {
                true => tab.redefine(true, window, cx),
                false => {
                    tab.show(now.clone(), window, cx);
                    cx.notify();
                }
            });
        });
    }
}

impl Render for DdlTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let reload = icon_button(IconName::RefreshCw, tr!("Reload"), true, cx)
            .on_click(cx.listener(|tab, _, window, cx| tab.reload(window, cx)));
        let copy = icon_button(IconName::Copy, tr!("Copy All"), self.known.is_some(), cx)
            .on_click(cx.listener(|tab, _, _, cx| cx.emit(Action::Copy(tab.editor.read(cx).text(cx)))));
        let can_submit = self.is_changed && self.waiting.is_none();
        let revert = icon_button(IconName::RotateCcw, tr!("Revert Changes"), can_submit, cx)
            .on_click(cx.listener(|tab, _, window, cx| tab.revert(window, cx)));
        let submit = tinted_icon_button(IconName::Upload, tr!("Submit"), can_submit, colors.success, cx)
            .on_click(cx.listener(|tab, _, window, cx| tab.submit(window, cx)));
        let bar = toolbar(cx)
            .child(reload)
            .child(copy)
            .when(self.can_change(), |bar| bar.child(toolbar_separator(cx)).child(revert).child(submit))
            .when(self.waiting.is_some(), |bar| bar.child(spinner(cx)))
            .child(div().flex_1())
            .child(small_text(self.source.title(), colors.text_muted));
        let error = self.error.as_ref().map(|error| error_bar(language::message(error).into_owned(), cx));
        v_flex()
            .size_full()
            .child(bar)
            .children(error)
            .child(div().flex_1().min_h_0().w_full().child(self.editor.clone()))
    }
}
