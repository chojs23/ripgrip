//! Read-only query results, and the controls they share with table data.

use std::{
    cmp::Ordering,
    path::{Path, PathBuf},
};

use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, SharedString, Subscription, Window,
    assets::IconName,
    component::{
        Sizable as _, Size, h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        menu::{DropdownMenu as _, PopupMenuItem},
        resizable::{h_resizable, resizable_panel},
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    px, relative,
};
use rdg_db::{Column, Engine, ResultSet, Value, ValueKind, export, export::Format};

use crate::{
    action::{Action, counted},
    grid::{Grid, GridEvent, GridModel},
    theme::{CODE_FONT, SMALL_TEXT, TEXT, palette},
    widgets::{icon_button, small_text, toggle_button, toolbar, toolbar_separator},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageMove {
    First,
    Previous,
    Next,
    Reload,
}

/// One result set of a console.
pub struct ResultView {
    /// The first table of the query. It names the tab and exported files.
    pub title: String,
    pub sql: String,
    /// The statement only reads, so it may run again to get another page or to
    /// export every row. Running an `INSERT ... RETURNING` again would add rows.
    repeatable: bool,
    engine: Engine,
    busy: bool,
    grid: Entity<Grid<LocalRows>>,
    filter: Entity<InputState>,
    value: Entity<ValuePanel>,
    show_value: bool,
    _subscriptions: [Subscription; 3],
}

/// What a result needs its console for.
#[derive(Clone)]
pub enum ResultRequest {
    Page(PageMove),
    /// Runs the query again and writes every row to the file.
    ExportAll {
        format: Format,
        path: PathBuf,
    },
}

impl EventEmitter<ResultRequest> for ResultView {}
impl EventEmitter<Action> for ResultView {}

/// The loaded rows, sorted and filtered in memory.
struct LocalRows {
    result: ResultSet,
    /// Positions in `result.rows`, in display order.
    visible: Vec<usize>,
    sort: Option<(usize, bool)>,
    filter: String,
}

impl LocalRows {
    fn new(result: ResultSet, sort: Option<(usize, bool)>, filter: String) -> Self {
        let mut rows = Self { result, visible: Vec::new(), sort, filter };
        rows.refresh();
        rows
    }

    fn refresh(&mut self) {
        let filter = self.filter.to_lowercase();
        let rows = &self.result.rows;
        self.visible = (0..rows.len())
            .filter(|&row| {
                filter.is_empty()
                    || rows[row].iter().any(|v| v.display().is_some_and(|text| text.to_lowercase().contains(&filter)))
            })
            .collect();
        if let Some((column, ascending)) = self.sort {
            self.visible.sort_by(|&a, &b| {
                let order = compare(&rows[a][column], &rows[b][column]);
                if ascending { order } else { order.reverse() }
            });
        }
    }
}

fn compare(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Null, Value::Null) => Ordering::Equal,
        (Value::Null, _) => Ordering::Less,
        (_, Value::Null) => Ordering::Greater,
        (Value::Number(a), Value::Number(b)) => {
            let number = |text: &str| text.parse::<f64>().unwrap_or(f64::NAN);
            number(a).total_cmp(&number(b))
        }
        _ => a.display().cmp(&b.display()),
    }
}

impl GridModel for LocalRows {
    fn columns(&self) -> &[Column] {
        &self.result.columns
    }
    fn row_count(&self) -> usize {
        self.visible.len()
    }
    fn value(&self, row: usize, column: usize) -> &Value {
        &self.result.rows[self.visible[row]][column]
    }
    fn row_label(&self, row: usize) -> String {
        (self.result.offset + self.visible[row] + 1).to_string()
    }
    fn sorted(&self, column: usize) -> Option<bool> {
        self.sort.filter(|(c, _)| *c == column).map(|(_, ascending)| ascending)
    }
}

impl ResultView {
    pub fn new(
        title: String,
        sql: String,
        repeatable: bool,
        engine: Engine,
        result: ResultSet,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let grid = cx.new(|cx| Grid::new(LocalRows::new(result, None, String::new()), window, cx));
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter loaded rows").clean_on_escape());
        let value = cx.new(|cx| ValuePanel::new(window, cx));
        let subscriptions = [
            cx.subscribe(&grid, |view, _, event: &GridEvent, cx| {
                // Query results cannot be changed, so sorting is all that can happen.
                if let GridEvent::Sort { column } = *event {
                    view.sort(column, cx);
                }
            }),
            cx.subscribe(&filter, |view, filter, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let filter = filter.read(cx).value().to_string();
                    view.rearrange(cx, |rows| rows.filter = filter);
                }
            }),
            cx.observe_in(&grid, window, |view, _, window, cx| view.show_value(window, cx)),
        ];
        Self {
            title,
            sql,
            repeatable,
            engine,
            busy: false,
            grid,
            filter,
            value,
            show_value: false,
            _subscriptions: subscriptions,
        }
    }

    /// Shows another page of the same query.
    pub fn replace(&mut self, result: ResultSet, cx: &mut Context<Self>) {
        let rows = self.grid.read(cx).model(cx);
        let same_columns = rows.result.columns == result.columns;
        let keep_place = same_columns && rows.result.offset == result.offset;
        let rows = LocalRows::new(result, rows.sort.filter(|_| same_columns), rows.filter.clone());
        self.grid.update(cx, |grid, cx| grid.replace(rows, keep_place, cx));
        cx.notify();
    }

    /// A busy session cannot load another page.
    pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        cx.notify();
    }

    fn result<'a>(&self, cx: &'a App) -> &'a ResultSet {
        &self.grid.read(cx).model(cx).result
    }

    pub fn offset(&self, cx: &App) -> usize {
        self.result(cx).offset
    }

    fn sort(&mut self, column: usize, cx: &mut Context<Self>) {
        self.rearrange(cx, |rows| {
            rows.sort = match rows.sort {
                Some((c, true)) if c == column => Some((c, false)),
                Some((c, false)) if c == column => None,
                _ => Some((column, true)),
            };
        });
    }

    fn rearrange(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut LocalRows)) {
        self.grid.update(cx, |grid, cx| {
            grid.clear_selection(cx);
            grid.change(cx, |rows| {
                change(rows);
                rows.refresh();
            });
            grid.scroll_to_top(cx);
        });
    }

    fn show_value(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.show_value {
            let grid = self.grid.clone();
            self.value.update(cx, |value, cx| value.follow(&grid, false, window, cx));
        }
    }

    fn export(&mut self, format: Format, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            Target::Clipboard => {
                for action in copy_as(self.result(cx), format, self.engine, &self.title) {
                    cx.emit(action);
                }
            }
            Target::File => choose_file(&self.title, format, window, cx, move |view, path, cx| {
                if view.repeatable {
                    cx.emit(ResultRequest::ExportAll { format, path });
                } else {
                    let action = save_loaded(view.result(cx), format, view.engine, &view.title, &path);
                    cx.emit(action);
                }
            }),
        }
    }
}

impl Render for ResultView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let result = self.result(cx);
        let view = cx.weak_entity();
        let label = small_text(page_label(result, None), colors.text);
        let pager = pager(label, result, self.repeatable && !self.busy, cx, {
            move |movement, _, cx| {
                let _ = view.update(cx, |_, cx| cx.emit(ResultRequest::Page(movement)));
            }
        });
        let view = cx.weak_entity();
        let exports = export_menus(cx, move |format, target, window, cx| {
            let _ = view.update(cx, |view, cx| view.export(format, target, window, cx));
        });
        let toggle = toggle_button(IconName::PanelRight, "Show Value Panel", self.show_value, cx).on_click(
            cx.listener(|view, _, window, cx| {
                view.show_value = !view.show_value;
                view.show_value(window, cx);
                cx.notify();
            }),
        );
        let filter = Input::new(&self.filter).aria_label("Filter loaded rows").with_size(Size::Small).w(px(180.));
        let bar = toolbar(cx)
            .child(pager)
            .child(toolbar_separator(cx))
            .child(exports)
            .child(div().flex_1())
            .child(filter)
            .child(toggle);
        let value = self.show_value.then(|| self.value.clone());
        v_flex().size_full().child(bar).child(beside_value(self.grid.clone().into_any_element(), value))
    }
}

/// Page buttons around a label.
pub fn pager(
    label: impl IntoElement,
    result: &ResultSet,
    enabled: bool,
    cx: &App,
    on_move: impl Fn(PageMove, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let button = |icon, name, enabled, movement| {
        let on_move = on_move.clone();
        icon_button(icon, name, enabled, cx).on_click(move |_, window, cx| on_move(movement, window, cx))
    };
    let back = enabled && result.offset > 0;
    h_flex()
        .gap(px(4.))
        .child(button(IconName::ChevronFirst, "First Page", back, PageMove::First))
        .child(button(IconName::ChevronLeft, "Previous Page", back, PageMove::Previous))
        .child(label)
        .child(button(IconName::ChevronRight, "Next Page", enabled && result.has_more, PageMove::Next))
        .child(button(IconName::RefreshCw, "Reload Page", enabled, PageMove::Reload))
}

/// "1-500 of 501+", or the exact number of rows once it is known.
pub fn page_label(result: &ResultSet, total: Option<&str>) -> String {
    let (offset, rows) = (result.offset, result.rows.len());
    if rows == 0 {
        return "0 rows".into();
    }
    let of = match total {
        Some(total) => total.to_owned(),
        None if result.has_more => format!("{}+", offset + rows),
        None => (offset + rows).to_string(),
    };
    format!("{}-{} of {of}", offset + 1, offset + rows)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Clipboard,
    File,
}

/// The "Copy as" and "Export" menus.
pub fn export_menus(cx: &App, on_choose: impl Fn(Format, Target, &mut Window, &mut App) + Clone + 'static) -> Div {
    let menu = |icon, title: &'static str, target| {
        let on_choose = on_choose.clone();
        icon_button(icon, title, true, cx).dropdown_menu(move |menu, _, _| {
            Format::ALL.into_iter().fold(menu.min_w(px(160.)).label(title), |menu, format| {
                let on_choose = on_choose.clone();
                let item = PopupMenuItem::new(format.label());
                menu.item(item.on_click(move |_, window, cx| on_choose(format, target, window, cx)))
            })
        })
    };
    h_flex().gap(px(4.)).child(menu(IconName::Copy, "Copy Page As", Target::Clipboard)).child(menu(
        IconName::FileDown,
        "Export All Rows",
        Target::File,
    ))
}

/// Asks for a file name, and continues once there is one.
pub fn choose_file<T: 'static>(
    table: &str,
    format: Format,
    window: &Window,
    cx: &mut Context<T>,
    then: impl FnOnce(&mut T, PathBuf, &mut Context<T>) + 'static,
) {
    let name = format!("{table}.{}", format.extension());
    let answer = cx.prompt_for_new_path(&std::env::home_dir().unwrap_or_default(), Some(&name));
    cx.spawn_in(window, async move |view, cx| {
        if let Ok(Ok(Some(path))) = answer.await {
            let _ = view.update(cx, |view, cx| then(view, path, cx));
        }
    })
    .detach();
}

pub fn copy_as(result: &ResultSet, format: Format, engine: Engine, table: &str) -> Vec<Action> {
    match export::to_string(result, format, engine, &rdg_db::complete::identifier(engine, table)) {
        Ok(text) => {
            let done = format!("{} copied as {}", counted(result.rows.len(), "row"), format.label());
            vec![Action::Copy(text), Action::info(done)]
        }
        Err(error) => vec![Action::error(error.message)],
    }
}

fn save_loaded(result: &ResultSet, format: Format, engine: Engine, table: &str, path: &Path) -> Action {
    let text = export::to_string(result, format, engine, &rdg_db::complete::identifier(engine, table));
    match text.and_then(|text| Ok(std::fs::write(path, text)?)) {
        Ok(()) => Action::info(format!("{} saved to {}", counted(result.rows.len(), "row"), path.display())),
        Err(error) => Action::error(error.message),
    }
}

// ----------------------------------------------------------------------------
// The value panel
// ----------------------------------------------------------------------------

/// Shows the selected cell in full, next to the grid.
pub struct ValuePanel {
    title: Option<SharedString>,
    text: Entity<TextareaState>,
    _changed: Subscription,
}

/// The text in the panel was changed by the user.
pub struct ValueEdited(pub String);

impl EventEmitter<ValueEdited> for ValuePanel {}

impl ValuePanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| TextareaState::new(window, cx));
        let changed = cx.subscribe(&text, |_, text, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.emit(ValueEdited(text.read(cx).value().to_string()));
            }
        });
        Self { title: None, text, _changed: changed }
    }

    /// Shows the cell that is selected in the grid now.
    pub fn follow<M: GridModel>(
        &mut self,
        grid: &Entity<Grid<M>>,
        editable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        let grid = grid.read(cx);
        let Some((row, column)) = grid.current(cx) else {
            self.title = None;
            return;
        };
        let model = grid.model(cx);
        let (column, value) = (&model.columns()[column], model.value(row, column));
        self.title = Some(format!("{}  {}", column.name, column.type_name).into());
        let mut text = value.display().unwrap_or_default();
        if !editable && column.kind == ValueKind::Json {
            text = pretty_json(&text).unwrap_or(text);
        }
        let hint = if *value == Value::Null { "<null>" } else { "" };
        self.text.update(cx, |state, cx| {
            state.set_placeholder(hint, window, cx);
            state.set_readonly(!editable, cx);
            // The panel also hears about its own edits. Setting the same text again
            // would move the caret.
            if state.value() != text {
                state.set_value(text, window, cx);
            }
        });
    }
}

impl Render for ValuePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let panel = v_flex().size_full().p(px(8.)).gap(px(6.)).border_l_1().border_color(colors.border);
        let Some(title) = self.title.clone() else {
            return panel.child(small_text("Select a cell to see its value", colors.text_faint));
        };
        let text = Textarea::new(&self.text).aria_label("Value").h(relative(1.)).text_size(TEXT);
        panel
            .child(div().text_size(SMALL_TEXT).text_color(colors.text_muted).truncate().child(title))
            .child(div().flex_1().min_h_0().font_family(CODE_FONT).child(text))
    }
}

/// A grid with the value panel at its right, if it is open.
pub fn beside_value(grid: AnyElement, value: Option<Entity<ValuePanel>>) -> Div {
    let open = value.is_some();
    let value = resizable_panel()
        .visible(open)
        .size(px(280.))
        .size_range(px(160.)..px(900.))
        .when_some(value, |panel, value| panel.child(value));
    let panels = h_resizable("value-split").child(resizable_panel().child(grid)).child(value);
    div().flex_1().min_h_0().w_full().child(panels)
}

fn pretty_json(text: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(text).ok().and_then(|v| serde_json::to_string_pretty(&v).ok())
}
