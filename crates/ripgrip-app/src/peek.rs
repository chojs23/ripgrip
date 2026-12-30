//! The window below a cell with the rows of other tables that belong to it, so that nobody has to leave the table to
//! see them.

use gpui_kit::{
    App, Context, Entity, FocusHandle, Focusable as _, Rems, SharedString, Subscription, WeakEntity, Window, actions,
    assets::IconName,
    component::{WindowExt as _, h_flex, v_flex},
    div,
    prelude::{FluentBuilder as _, *},
    px, size,
};
use ripgrip_db::{
    DataSource, ResultSet, Window as RowWindow, edit,
    navigate::{Link, links},
};
use uuid::Uuid;

use crate::{
    app::Back,
    backend::{Command, Event, SessionHandle},
    data_view::{DataEvent, DataView},
    grid::{Grid, GridEvent, GridModel as _},
    keys::bind,
    language::tr,
    table_data::{Arrangement, TableData},
    theme::{TEXT, code_row_height, dp, palette, pixels, text_font},
    widgets::{choice, error_bar, icon_button, small_text, speaks, spinner},
    workspace::Workspace,
};

const MOST_ROWS: usize = 10;
/// The columns of a single row are lines too. The others can be scrolled to.
const MOST_LINES: f32 = 14.;
const MOST_WIDTH: Rems = dp(720.);

actions!(peek, [Close, GoThere]);

pub fn bind_keys(cx: &mut App) {
    bind("escape", Close, Some("Peek"), cx);
    // This has to come before the key of the grid.
    bind("enter", GoThere, Some("Peek > Grid"), cx);
}

/// It is open as long as the focus is in it, or in a dialog that was opened from it.
pub struct Peek {
    /// The view with the cell that the window is below.
    owner: WeakEntity<DataView>,
    source: DataSource,
    workspace: Entity<Workspace>,
    session: SessionHandle,
    cell: Origin,
    /// The cells that have led here, for the way back.
    before: Vec<Origin>,
    data: Entity<DataView>,
    /// What the server works on.
    asked: Option<Question>,
    error: Option<String>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 4],
}

enum Question {
    Current,
    /// The user wants to see other rows by now.
    Old,
}

/// A cell, by what belongs to it.
struct Origin {
    ends: Vec<End>,
    /// The one that is shown.
    chosen: usize,
    /// Where the user was in its rows.
    place: (usize, usize),
}

/// The rows at the other end of a link.
struct End {
    schema: String,
    table: String,
    filter: String,
    name: SharedString,
}

impl Origin {
    /// `None` if nothing belongs to the current cell.
    fn of(grid: &Grid<TableData>, cx: &App) -> Option<Self> {
        let (row, column) = grid.current(cx)?;
        let rows = grid.model(cx);
        let end = |((link, filter), name): ((&Link, String), String)| End {
            schema: link.schema.clone(),
            table: link.table.clone(),
            filter,
            name: name.into(),
        };
        let ends: Vec<_> = rows.followed(row, column).into_iter().zip(rows.links(row, column)).map(end).collect();
        (!ends.is_empty()).then_some(Self { ends, chosen: 0, place: (0, 0) })
    }

    fn end(&self) -> &End {
        &self.ends[self.chosen]
    }
}

impl Drop for Peek {
    /// The server would go on looking for nobody.
    fn drop(&mut self) {
        if self.asked.is_some() {
            self.session.cancel();
        }
    }
}

impl Peek {
    /// Opens the window for the current cell of a grid, if something belongs to it. It takes a session of its own, so
    /// what runs in the tab is not in the way.
    pub fn open(
        owner: WeakEntity<DataView>,
        grid: &Entity<Grid<TableData>>,
        workspace: &Entity<Workspace>,
        source: Uuid,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(source) = workspace.read(cx).source(source).cloned() else { return };
        let Some(cell) = Origin::of(grid.read(cx), cx) else { return };
        let backend = workspace.read(cx).backend.clone();
        let peek = cx.new(|cx| {
            let data = cx.new(|cx| DataView::new(TableData::default(), source.engine, "", window, cx));
            data.update(cx, |data, cx| data.keep_colors(workspace, source.id, cx));
            let (shown, focus) = (data.read(cx).grid.clone(), cx.focus_handle());
            let subscriptions = [
                cx.subscribe_in(&data, window, Self::on_data),
                cx.subscribe(&shown, |peek, _, event: &GridEvent, cx| {
                    if matches!(event, GridEvent::Peek) {
                        peek.go_on(cx);
                    }
                }),
                cx.on_focus_out(&focus, window, |peek, _, window, cx| {
                    // Another app has the keyboard only for a while.
                    if window.is_window_active() && !window.has_active_dialog(cx) {
                        peek.close(window, cx);
                    }
                }),
                // After a dialog the app can give the focus to the tab, as it does not know about this window.
                cx.on_focus_lost(window, |peek, window, cx| {
                    let focus = peek.data.focus_handle(cx);
                    if focus.is_rendered(window) && !window.has_active_dialog(cx) {
                        focus.focus(window, cx);
                    }
                }),
            ];
            let mut peek = Self {
                owner,
                session: backend.session(&source, window, cx, Self::on_event),
                source,
                workspace: workspace.clone(),
                cell,
                before: Vec::new(),
                data,
                asked: None,
                error: None,
                focus,
                _subscriptions: subscriptions,
            };
            peek.ask(cx);
            peek
        });
        let focus = peek.read(cx).data.focus_handle(cx);
        grid.update(cx, |grid, cx| grid.open_below(peek.into(), cx));
        // A menu that has opened the window first gives the focus back to the grid.
        window.defer(cx, move |window, cx| focus.focus(window, cx));
    }

    /// Asks the server for the rows. There is one question at a time.
    fn ask(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        cx.notify();
        if self.asked.is_some() {
            // The next question follows when this one has ended.
            self.session.cancel();
            return self.asked = Some(Question::Old);
        }
        let End { schema, table, filter, .. } = self.cell.end();
        let statements = vec![edit::table_query(self.source.engine, schema, table, filter, "")];
        let window = RowWindow { offset: 0, limit: Some(MOST_ROWS) };
        self.session.send(Command::Run { statements, window, afresh: true, keeper: None });
        self.asked = Some(Question::Current);
    }

    fn on_event(&mut self, event: Event, _: &mut Window, cx: &mut Context<Self>) {
        let Event::Finished(execution) = event else { return };
        if let Some(Question::Old) = self.asked.take() {
            return self.ask(cx);
        }
        let (result, error) = match execution.result {
            Ok((results, _)) => (results.into_iter().next().unwrap_or_default(), None),
            Err(error) => (ResultSet::default(), Some(error.message)),
        };
        self.error = error;
        self.show(result, cx);
        cx.notify();
    }

    fn show(&mut self, result: ResultSet, cx: &mut Context<Self>) {
        let End { schema, table, .. } = self.cell.end();
        let (id, workspace) = (self.source.id, self.workspace.read(cx));
        let mut rows = match workspace.table(id, schema, table).filter(|table| !table.is_brief) {
            Some(table) => TableData::of_table(result, table, None, &[]),
            None => TableData::of_query(result, Arrangement::default()),
        };
        let catalog = workspace.catalog(id);
        rows.links = catalog.map(|catalog| links(&rows.result, self.source.engine, catalog)).unwrap_or_default();
        let (count, (row, column), table) = (rows.row_count(), self.cell.place, table.clone());
        self.data.update(cx, |view, cx| {
            view.table = table;
            view.replace(rows, false, cx);
            view.grid.update(cx, |grid, cx| {
                // One row is easier to read with its columns below each other.
                grid.set_turned(count == 1, cx);
                if let Some(last) = count.checked_sub(1) {
                    grid.show(row.min(last), column, cx);
                }
            });
        });
    }

    // ------------------------------------------------------------------------
    // What the user does
    // ------------------------------------------------------------------------

    fn on_data(&mut self, _: &Entity<DataView>, event: &DataEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            &DataEvent::Sort { column, adds } => self.data.update(cx, |data, cx| data.sort(column, adds, cx)),
            DataEvent::Follow { schema, table, filter } => {
                let (schema, table, filter) = (schema.clone(), table.clone(), filter.clone());
                self.leave_for(DataEvent::Follow { schema, table, filter }, window, cx);
            }
            DataEvent::Tell(status) => {
                let _ = self.owner.update(cx, |_, cx| cx.emit(DataEvent::Tell(status.clone())));
            }
            // Nothing else can be done with these rows.
            _ => {}
        }
    }

    fn go_there(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let End { schema, table, filter, .. } = self.cell.end();
        let (schema, table, filter) = (schema.clone(), table.clone(), filter.clone());
        self.leave_for(DataEvent::Follow { schema, table, filter }, window, cx);
    }

    fn leave_for(&mut self, event: DataEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.close(window, cx);
        let _ = self.owner.update(cx, |_, cx| cx.emit(event));
    }

    fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        (self.cell.chosen, self.cell.place) = (index, (0, 0));
        self.ask(cx);
    }

    /// Shows what belongs to a cell in here.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        let grid = self.data.read(cx).grid.read(cx);
        let next = Origin::of(grid, cx).zip(grid.current(cx)).filter(|_| self.asked.is_none());
        let Some((next, place)) = next else { return };
        self.cell.place = place;
        self.before.push(std::mem::replace(&mut self.cell, next));
        self.ask(cx);
    }

    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // In front of the first cell, the key is for the tabs.
        let Some(before) = self.before.pop() else { return cx.propagate() };
        self.cell = before;
        self.data.focus_handle(cx).focus(window, cx);
        self.ask(cx);
    }

    /// The focus goes back to the grid, unless the user has already moved it elsewhere.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_focus = self.focus.contains_focused(window, cx);
        let Some(owner) = self.owner.upgrade() else { return };
        owner.read(cx).grid.clone().update(cx, |grid, cx| match has_focus {
            _ if !grid.is_open_below(cx) => {}
            true => grid.cancel_edit(window, cx),
            false => grid.commit(cx),
        });
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn title(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let names: Vec<_> = self.cell.ends.iter().map(|end| end.name.clone()).collect();
        if let [name] = &names[..] {
            return speaks(div().id("title"), name.clone()).truncate().child(name.clone()).into_any_element();
        }
        let peek = cx.weak_entity();
        let choose = move |index, _: &mut Window, cx: &mut App| {
            let _ = peek.update(cx, |peek, cx| peek.choose(index, cx));
        };
        choice(tr!("Table"), 0..names.len(), self.cell.chosen, move |index| names[index].clone(), choose)
            .into_any_element()
    }
}

impl Render for Peek {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let (view, is_waiting) = (self.data.read(cx), self.asked.is_some());
        let result = &view.data(cx).result;
        let (count, has_more) = (result.rows.len(), result.has_more);
        // Without rows there is nothing to see of the grid, but it still has the focus.
        let full = if count > 0 { view.grid.read(cx).full_size(cx) } else { size(px(0.), px(0.)) };
        let back = (!self.before.is_empty()).then(|| {
            icon_button(IconName::ChevronLeft, tr!("Back"), true, cx)
                .on_click(cx.listener(|peek, _, window, cx| peek.go_back(window, cx)))
        });
        let go = icon_button(IconName::ArrowRight, tr!("Go to Referenced Row"), true, cx)
            .on_click(cx.listener(|peek, _, window, cx| peek.go_there(window, cx)));
        let header = h_flex()
            .gap(dp(6.))
            .children(back)
            .child(div().flex_1().min_w_0().child(self.title(cx)))
            .when(is_waiting, |header| header.child(spinner(cx)))
            .child(go);
        let room = window.viewport_size();
        let rows = div()
            .w(full.width)
            .min_w_full()
            .max_w(pixels(MOST_WIDTH, cx).min(room.width * 0.8))
            .h(full.height)
            .max_h((code_row_height(cx) * MOST_LINES).min(room.height * 0.4))
            .when(is_waiting, |rows| rows.opacity(0.5))
            .child(self.data.clone());
        let is_empty = count == 0 && !is_waiting && self.error.is_none();
        let empty = is_empty.then(|| small_text(tr!("No rows"), colors.text_muted).px(dp(8.)));
        let more = has_more.then(|| small_text(tr!("First {count} rows", count), colors.text_muted).px(dp(8.)));
        v_flex()
            .key_context("Peek")
            .track_focus(&self.focus)
            .on_action(cx.listener(|peek, _: &Close, window, cx| peek.close(window, cx)))
            .on_action(cx.listener(|peek, _: &GoThere, window, cx| peek.go_there(window, cx)))
            .on_action(cx.listener(|peek, _: &Back, window, cx| peek.go_back(window, cx)))
            // A menu or a dialog of the rows can reach over the edge of the window, and takes the click by itself.
            .on_mouse_down_out(cx.listener(|peek, _, window, cx| {
                if peek.data.focus_handle(cx).is_focused(window) {
                    // The click can also be for a cell, which then closes the window by itself.
                    cx.defer_in(window, Self::close);
                }
            }))
            .occlude()
            .min_w(dp(300.))
            .p(dp(6.))
            .gap(dp(6.))
            .rounded(dp(6.))
            .border_1()
            .border_color(colors.control_edge)
            .bg(colors.popup)
            .shadow_md()
            .font_family(text_font(cx))
            .text_size(TEXT)
            .text_color(colors.text)
            .child(header)
            .children(self.error.clone().map(|error| error_bar(error, cx)))
            .child(rows)
            .children(empty)
            .children(more)
    }
}
