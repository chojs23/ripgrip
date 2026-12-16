//! The data editor: one table, page by page, with edits that are submitted together.

use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Window,
    assets::IconName,
    component::{
        Icon, Sizable as _, Size, WindowExt as _, h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        spinner::Spinner,
        tooltip::Tooltip,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    px,
};
use rdg_db::{DataSource, Engine, ErrorKind, Table, Value, Window as RowWindow, edit};

use crate::{
    action::{Action, counted},
    backend::{Command, Event, SessionHandle},
    console::PAGE_SIZE,
    grid::{Grid, GridEvent, GridModel as _},
    results::{
        PageMove, Target, ValueEdited, ValuePanel, beside_value, choose_file, copy_as, export_menus, page_label, pager,
    },
    table_data::TableData,
    theme::{CODE_FONT, SMALL_TEXT, TEXT, palette},
    widgets::{
        Question, ask, dialog_footer, icon_button, icon_label, plain, text_button, tinted_icon_button, toggle_button,
        toolbar, toolbar_separator,
    },
    workspace::Workspace,
};

pub struct TableTab {
    pub source: DataSource,
    pub schema: String,
    pub table: String,
    /// The structure as last seen in the catalog.
    info: Table,
    workspace: Entity<Workspace>,
    session: SessionHandle,
    /// New settings that wait until the running statement is done.
    next_source: Option<DataSource>,
    pub grid: Entity<Grid<TableData>>,
    filter: Entity<InputState>,
    order: Entity<InputState>,
    /// The page that was asked for last, and the one in the grid.
    requested: Page,
    shown: Option<Page>,
    /// Set by clicking a header. Typing an ORDER BY by hand clears it.
    sort: Option<(String, bool)>,
    total: Option<String>,
    busy: bool,
    error: Option<String>,
    value: Entity<ValuePanel>,
    show_value: bool,
    _subscriptions: [Subscription; 6],
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Page {
    offset: usize,
    filter: String,
    order: String,
}

impl EventEmitter<Action> for TableTab {}

impl Focusable for TableTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.grid.focus_handle(cx)
    }
}

impl TableTab {
    pub fn new(
        workspace: &Entity<Workspace>,
        source: DataSource,
        schema: String,
        info: Table,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let backend = workspace.read(cx).backend.clone();
        let grid = cx.new(|cx| Grid::new(TableData::default(), window, cx));
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("id > 100 AND status = 'new'"));
        let order = cx.new(|cx| InputState::new(window, cx).placeholder("created_at DESC"));
        let value = cx.new(|cx| ValuePanel::new(window, cx));
        let subscriptions = [
            cx.subscribe_in(&grid, window, |tab, _, event: &GridEvent, window, cx| tab.on_grid(event, window, cx)),
            cx.observe_in(&grid, window, |tab, _, window, cx| {
                tab.show_value(window, cx);
                cx.notify();
            }),
            cx.subscribe_in(&filter, window, |tab, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    tab.request(tab.page(0, cx), window, cx);
                }
            }),
            cx.subscribe_in(&order, window, |tab, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => tab.sort = None,
                InputEvent::PressEnter { .. } => tab.request(tab.page(0, cx), window, cx),
                _ => {}
            }),
            cx.subscribe(&value, |tab, _, ValueEdited(text), cx| {
                if let Some((row, column)) = tab.grid.read(cx).current(cx) {
                    tab.edit(row, column, text, cx);
                }
            }),
            cx.observe_in(workspace, window, |tab, workspace, window, cx| {
                tab.workspace_changed(&workspace, window, cx);
            }),
        ];
        let mut tab = Self {
            session: backend.session(&source, window, cx, Self::on_event),
            workspace: workspace.clone(),
            source,
            schema,
            table: info.name.clone(),
            info,
            next_source: None,
            grid,
            filter,
            order,
            requested: Page::default(),
            shown: None,
            sort: None,
            total: None,
            busy: false,
            error: None,
            value,
            show_value: false,
            _subscriptions: subscriptions,
        };
        tab.load(Page::default(), cx);
        tab
    }

    fn data<'a>(&self, cx: &'a App) -> &'a TableData {
        self.grid.read(cx).model(cx)
    }

    fn change<R>(&self, cx: &mut Context<Self>, change: impl FnOnce(&mut TableData) -> R) -> R {
        self.grid.update(cx, |grid, cx| grid.change(cx, change))
    }

    /// Why closing this tab would lose something.
    pub fn unsaved(&self, cx: &App) -> Option<String> {
        let typed = usize::from(self.grid.read(cx).has_uncommitted_text(cx));
        let count = self.data(cx).changes().len() + typed;
        (count > 0).then(|| format!("{}: {} not submitted.", self.table, counted(count, "change")))
    }

    fn is_editable(&self) -> bool {
        !self.info.kind.is_view() && !self.source.read_only
    }

    fn engine(&self) -> Engine {
        self.source.engine
    }

    fn workspace_changed(&mut self, workspace: &Entity<Workspace>, window: &Window, cx: &mut Context<Self>) {
        let workspace = workspace.read(cx);
        if let Some(table) = workspace.table(self.source.id, &self.schema, &self.table).filter(|t| **t != self.info) {
            self.info = table.clone();
        }
        if let Some(source) = workspace.source(self.source.id).filter(|s| **s != self.source) {
            self.next_source = Some(source.clone());
            self.use_next_source(window, cx);
        }
    }

    fn use_next_source(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if let Some(source) = self.next_source.take() {
            let backend = self.workspace.read(cx).backend.clone();
            self.session = backend.session(&source, window, cx, Self::on_event);
            self.source = source;
            let editable = self.is_editable();
            self.change(cx, |data| data.editable = editable);
            cx.notify();
        }
    }

    // ------------------------------------------------------------------------
    // Loading and submitting
    // ------------------------------------------------------------------------

    /// Puts text from an open cell editor into the data, and then goes on.
    fn after_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.grid.update(cx, |grid, cx| grid.commit(cx));
        // The grid reports the edit as an event, which arrives before this.
        cx.defer_in(window, then);
    }

    /// The page at `offset`, with the filter and order that are in the fields now.
    fn page(&self, offset: usize, cx: &App) -> Page {
        let text = |field: &Entity<InputState>| field.read(cx).value().to_string();
        Page { offset, filter: text(&self.filter), order: text(&self.order) }
    }

    /// Loads a page, after asking if that would throw away edits.
    fn request(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.after_edit(window, cx, |tab, window, cx| {
            let count = tab.data(cx).changes().len();
            if count == 0 {
                return tab.load(page, cx);
            }
            let question = Question {
                title: "Discard Changes?",
                message: format!("{} not submitted. Loading new data discards all changes.", counted(count, "change")),
                button: "Discard",
            };
            let tab = cx.weak_entity();
            ask(question, window, cx, move |_, cx| {
                let _ = tab.update(cx, |tab, cx| tab.load(page.clone(), cx));
            });
        });
    }

    fn load(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.requested.filter != page.filter {
            self.total = None;
        }
        let sql = edit::table_query(self.engine(), &self.schema, &self.table, &page.filter, &page.order);
        let window = RowWindow { offset: page.offset, limit: Some(PAGE_SIZE) };
        self.requested = page;
        self.send(Command::Run { statements: vec![sql], window }, cx);
    }

    fn send(&mut self, command: Command, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        self.session.send(command);
        cx.notify();
    }

    fn done(&mut self, error: Option<String>, window: &Window, cx: &mut Context<Self>) {
        self.busy = false;
        if error.is_some() {
            self.error = error;
        }
        self.use_next_source(window, cx);
        cx.notify();
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request(self.page(self.data(cx).result.offset, cx), window, cx);
    }

    fn statements(&self, cx: &App) -> Vec<String> {
        self.data(cx).changes().iter().map(|c| c.to_sql(self.engine(), &self.schema, &self.table)).collect()
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.after_edit(window, cx, |tab, _, cx| {
            let statements = tab.statements(cx);
            if !statements.is_empty() && !tab.busy {
                tab.send(Command::Apply(statements), cx);
            }
        });
    }

    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Finished(execution) => match execution.result {
                Ok((results, _)) => {
                    let Some(result) = results.into_iter().next() else { return };
                    let data = TableData::new(result, &self.info, self.is_editable(), self.sort.clone());
                    let reloaded = self.shown.as_ref() == Some(&self.requested);
                    self.grid.update(cx, |grid, cx| grid.replace(data, reloaded, cx));
                    self.shown = Some(self.requested.clone());
                }
                Err(error) => {
                    if error.kind == ErrorKind::Auth {
                        cx.emit(Action::AskPassword(self.source.id));
                    }
                    self.error = Some(error.message);
                }
            },
            Event::RunDone => self.done(None, window, cx),
            Event::Applied(Ok(())) => {
                cx.emit(Action::info(format!("Changes to {} submitted", self.table)));
                self.total = None;
                self.change(cx, TableData::accept);
                self.busy = false;
                // Only the database knows defaults and what triggers have changed.
                self.load(self.page(self.data(cx).result.offset, cx), cx);
            }
            Event::Applied(Err(error)) => self.done(Some(error.message), window, cx),
            Event::Counted(result) => {
                let error = match result {
                    Ok(total) => {
                        self.total = Some(total);
                        None
                    }
                    Err(error) => Some(error.message),
                };
                self.done(error, window, cx);
            }
            Event::Exported(result) => {
                self.done(None, window, cx);
                cx.emit(match result {
                    Ok((path, rows)) => {
                        Action::info(format!("{} exported to {}", counted(rows, "row"), path.display()))
                    }
                    Err(error) => Action::error(error.message),
                });
            }
            Event::Started { .. } | Event::Transaction { .. } => {}
        }
    }

    // ------------------------------------------------------------------------
    // Editing
    // ------------------------------------------------------------------------

    fn on_grid(&mut self, event: &GridEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            GridEvent::Edit { row, column, text } => self.edit(*row, *column, text, cx),
            GridEvent::SetNull => {
                let grid = self.grid.read(cx);
                let (Some(rows), Some(columns)) = (grid.selected_rows(cx), grid.selected_columns(cx)) else { return };
                self.change(cx, |data| {
                    for (row, column) in rows.flat_map(|row| columns.clone().map(move |column| (row, column))) {
                        if data.is_editable(column) {
                            data.set(row, column, Value::Null);
                        }
                    }
                });
            }
            GridEvent::DeleteRows => self.delete_rows(cx),
            GridEvent::Sort { column } => self.sort_by(*column, window, cx),
        }
    }

    fn edit(&mut self, row: usize, column: usize, text: &str, cx: &mut Context<Self>) {
        self.change(cx, |data| {
            let value = Value::parse(text, data.result.columns[column].kind);
            data.set(row, column, value);
        });
    }

    fn add_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (row, column) = self.change(cx, |data| (data.add_row(), data.first_value_column()));
        self.grid.update(cx, |grid, cx| grid.select(row, column, window, cx));
    }

    fn delete_rows(&mut self, cx: &mut Context<Self>) {
        if let Some(rows) = self.grid.read(cx).selected_rows(cx) {
            self.change(cx, |data| data.delete(rows));
        }
    }

    fn revert(&mut self, cx: &mut Context<Self>) {
        self.change(cx, TableData::revert);
        self.grid.update(cx, |grid, cx| grid.clear_selection(cx));
    }

    /// Sorts in the database, as the loaded page is only a part of the table.
    fn sort_by(&mut self, column: usize, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.data(cx);
        let name = data.result.columns[column].name.clone();
        self.sort = match data.sorted(column) {
            None => Some((name, true)),
            Some(true) => Some((name, false)),
            Some(false) => None,
        };
        let order = self.sort.as_ref().map_or_else(String::new, |(name, ascending)| {
            format!("{}{}", edit::quote(self.engine(), name), if *ascending { "" } else { " DESC" })
        });
        self.order.update(cx, |field, cx| field.set_value(order, window, cx));
        self.request(self.page(0, cx), window, cx);
    }

    fn show_value(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.show_value {
            let grid = self.grid.clone();
            let editable = grid.read(cx).can_edit(cx);
            self.value.update(cx, |value, cx| value.follow(&grid, editable, window, cx));
        }
    }

    fn preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.after_edit(window, cx, |tab, window, cx| {
            let sql = tab.statements(cx).join(";\n") + ";";
            let text = cx.new(|cx| {
                let mut text = TextareaState::new(window, cx).default_value(sql);
                text.set_readonly(true, cx);
                text
            });
            let tab = cx.weak_entity();
            window.open_dialog(cx, move |dialog, _, cx| {
                let submit = {
                    let tab = tab.clone();
                    move |window: &mut Window, cx: &mut App| {
                        let _ = tab.update(cx, |tab, cx| tab.submit(window, cx));
                    }
                };
                let (enter, click) = (submit.clone(), submit);
                let sql = Textarea::new(&text).aria_label("Pending Changes").h(px(320.)).text_size(TEXT);
                plain(dialog, cx)
                    .w(px(640.))
                    .title("Preview Pending Changes")
                    .child(div().font_family(CODE_FONT).child(sql))
                    .on_ok(move |_, window, cx| {
                        enter(window, cx);
                        true
                    })
                    .footer(dialog_footer("Submit", true, move |window, cx| {
                        window.close_dialog(cx);
                        click(window, cx);
                    }))
            });
        });
    }

    fn count(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            let sql = edit::count_query(self.engine(), &self.schema, &self.table, &self.requested.filter);
            self.send(Command::Count(sql), cx);
        }
    }

    fn export(&mut self, format: rdg_db::export::Format, target: Target, window: &Window, cx: &mut Context<Self>) {
        match target {
            Target::Clipboard => {
                for action in copy_as(&self.data(cx).result, format, self.engine(), &self.table) {
                    cx.emit(action);
                }
            }
            Target::File => choose_file(&self.table.clone(), format, window, cx, move |tab, path, cx| {
                let Page { filter, order, .. } = &tab.requested;
                let sql = edit::table_query(tab.engine(), &tab.schema, &tab.table, filter, order);
                let table = rdg_db::complete::identifier(tab.engine(), &tab.table);
                tab.send(Command::Export { sql, table, format, path }, cx);
            }),
        }
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn controls(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let (data, idle) = (self.data(cx), !self.busy);
        let editable = data.editable && idle;
        let changed = editable && (data.has_changes() || self.grid.read(cx).has_uncommitted_text(cx));
        let deletable = editable && self.grid.read(cx).current(cx).is_some();

        let label = text_button("count", page_label(&data.result, self.total.as_deref()), colors.text)
            .text_size(SMALL_TEXT)
            .whitespace_nowrap()
            .tooltip(|window, cx| Tooltip::new("Count all rows").build(window, cx))
            .on_click(cx.listener(|tab, _, _, cx| tab.count(cx)));
        let tab = cx.weak_entity();
        let pager = pager(label, &data.result, idle, cx, move |movement, window, cx| {
            let _ = tab.update(cx, |tab, cx| {
                let offset = tab.data(cx).result.offset;
                let offset = match movement {
                    PageMove::First => 0,
                    PageMove::Previous => offset.saturating_sub(PAGE_SIZE),
                    PageMove::Next => offset + PAGE_SIZE,
                    PageMove::Reload => offset,
                };
                tab.request(tab.page(offset, cx), window, cx);
            });
        });
        let tab = cx.weak_entity();
        let exports = export_menus(cx, move |format, target, window, cx| {
            let _ = tab.update(cx, |tab, cx| tab.export(format, target, window, cx));
        });
        let add = icon_button(IconName::Plus, "Add Row", editable, cx);
        let delete = icon_button(IconName::Minus, "Delete Rows", deletable, cx);
        let revert = icon_button(IconName::RotateCcw, "Revert Changes", changed, cx);
        let preview = icon_button(IconName::Code, "Preview Pending Changes", changed, cx);
        let submit = tinted_icon_button(IconName::Upload, "Submit", changed, colors.success, cx);
        let cancel = tinted_icon_button(IconName::Square, "Cancel", true, colors.danger, cx);
        let toggle = toggle_button(IconName::PanelRight, "Show Value Panel", self.show_value, cx);

        toolbar(cx)
            .child(pager)
            .child(toolbar_separator(cx))
            .child(add.on_click(cx.listener(|tab, _, window, cx| tab.add_row(window, cx))))
            .child(delete.on_click(cx.listener(|tab, _, _, cx| tab.delete_rows(cx))))
            .child(revert.on_click(cx.listener(|tab, _, _, cx| tab.revert(cx))))
            .child(preview.on_click(cx.listener(|tab, _, window, cx| tab.preview(window, cx))))
            .child(submit.on_click(cx.listener(|tab, _, window, cx| tab.submit(window, cx))))
            .child(toolbar_separator(cx))
            .child(exports)
            .when(self.busy, |bar| {
                bar.child(Spinner::new().with_size(Size::Size(px(14.))).color(colors.text_muted))
                    .child(cancel.on_click(cx.listener(|tab, _, _, _| tab.session.cancel())))
            })
            .child(div().flex_1())
            .when(self.source.read_only, |bar| bar.child(read_only_mark(cx)))
            .child(toggle.on_click(cx.listener(|tab, _, window, cx| {
                tab.show_value = !tab.show_value;
                tab.show_value(window, cx);
                cx.notify();
            })))
    }

    /// `WHERE` and `ORDER BY`, written as SQL and applied with Enter.
    fn filter_bar(&self, cx: &App) -> Div {
        let colors = palette(cx);
        let field = |name: &'static str, state| {
            let input = Input::new(state).aria_label(name).appearance(false).with_size(Size::Small).text_size(TEXT);
            h_flex()
                .flex_1()
                .min_w_0()
                .child(div().text_color(colors.keyword).child(name))
                .child(div().flex_1().min_w_0().child(input))
        };
        toolbar(cx)
            .h(px(30.))
            .font_family(CODE_FONT)
            .text_size(TEXT)
            .child(field("WHERE", &self.filter))
            .child(field("ORDER BY", &self.order))
    }
}

/// A lock, for data sources that must not be changed.
pub fn read_only_mark(cx: &App) -> impl IntoElement + use<> {
    let lock = Icon::new(IconName::Lock).size(px(14.)).text_color(palette(cx).warning);
    div().id("read-only").tooltip(|window, cx| Tooltip::new("Read-only").build(window, cx)).child(lock)
}

impl Render for TableTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let error = self.error.clone().map(|error| {
            let message = icon_label(IconName::CircleAlert, error, colors.danger);
            message.px(px(12.)).py(px(6.)).border_b_1().border_color(colors.border)
        });
        let value = self.show_value.then(|| self.value.clone());
        v_flex()
            .size_full()
            .child(self.controls(cx))
            .child(self.filter_bar(cx))
            .children(error)
            .child(beside_value(self.grid.clone().into_any_element(), value))
    }
}
