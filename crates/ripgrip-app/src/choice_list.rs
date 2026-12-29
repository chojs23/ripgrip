//! The list below a cell with what can stand in it: the labels of an enum, true and false, or the rows that a foreign
//! key can lead to.

use std::{ops::Range, time::Duration};

use gpui_kit::{
    App, Context, Entity, Focusable as _, ScrollStrategy, SharedString, Subscription, Task, UniformListScrollHandle,
    WeakEntity, Window, actions,
    assets::IconName,
    component::{
        Icon, Sizable as _, Size,
        input::{InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    relative, uniform_list,
};
use ripgrip_db::{
    DataSource,
    choices::{Choice, Choices, ChoicesFrom},
};

use crate::{
    backend::{Command, Event, SessionHandle},
    data_view::DataView,
    grid::{Grid, GridModel as _},
    keys::bind,
    language::tr,
    pick_dialog::one_line,
    search_list::{Key, search_row},
    settings::settings,
    table_data::TableData,
    theme::{ROW_HEIGHT, TEXT, code_font, dp, palette, text_font},
    widgets::{error_bar, small_text, spinner, text_field},
    workspace::Workspace,
};

const MOST_LINES: usize = 10;
/// The user may go on typing. Nobody waits for the rows that fit to half of a word.
const PAUSE: Duration = Duration::from_millis(200);

actions!(choice_list, [Pick]);

pub fn bind_keys(cx: &mut App) {
    // This has to come before the key of the field.
    bind("enter", Pick, Some("ChoiceList > Input"), cx);
}

pub struct ChoiceList {
    grid: WeakEntity<Grid<TableData>>,
    /// Those that get what the user picks, one for each value of a choice.
    columns: Vec<usize>,
    /// What is in the cell.
    current: Line,
    takes_null: bool,
    from: ChoicesFrom,
    /// `None` if the type of the column tells everything.
    session: Option<SessionHandle>,
    search: Entity<InputState>,
    answer: Option<Answer>,
    /// The text that the server looks for now.
    asked: Option<String>,
    /// Runs until the user stops typing.
    pause: Option<Task<()>>,
    error: Option<String>,
    /// The part of the answer that has the typed text, and NULL.
    lines: Vec<Line>,
    selected: usize,
    /// So many lines have room. This never gets less, as the list could jump to the other side of its cell.
    room: usize,
    scroll: UniformListScrollHandle,
    _typed: Subscription,
}

struct Answer {
    search: String,
    choices: Choices,
}

impl Answer {
    /// Whether it has everything that the server could find for this text.
    fn covers(&self, text: &str) -> bool {
        self.search == text || !self.choices.has_more && text.starts_with(&self.search)
    }
}

#[derive(Clone)]
enum Line {
    Null,
    Row(Choice),
}

impl Line {
    fn values(&self) -> Option<&[String]> {
        match self {
            Line::Null => None,
            Line::Row(choice) => Some(&choice.values),
        }
    }
}

impl Drop for ChoiceList {
    /// The server would go on looking for nobody.
    fn drop(&mut self) {
        if let Some(session) = self.session.as_ref().filter(|_| self.asked.is_some()) {
            session.cancel();
        }
    }
}

impl ChoiceList {
    /// Opens the list for the current cell of a grid, with this text in its field. It takes a session of its own, so
    /// what runs in the tab is not in the way.
    pub fn open(
        data: &Entity<DataView>,
        search: &str,
        source: &DataSource,
        workspace: &Entity<Workspace>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let grid = data.read(cx).grid.clone();
        let rows = grid.read(cx).model(cx);
        let Some((row, column)) = grid.read(cx).current(cx) else { return };
        let Some((columns, from)) = rows.choices(column) else { return };
        let values = columns.iter().map(|column| rows.value(row, *column).display()).collect::<Option<Vec<_>>>();
        let current = values.map_or(Line::Null, |values| Line::Row(Choice { values, note: String::new() }));
        let takes_null = rows.can_be_null(column);
        let backend = workspace.read(cx).backend.clone();
        let list = cx.new(|cx| {
            let search = cx.new(|cx| {
                let mut field = InputState::new(window, cx).default_value(search.to_owned());
                field.set_selected_range(search.len()..search.len(), cx);
                field
            });
            let typed = cx.subscribe_in(&search, window, |list: &mut Self, _, event, window, cx| match event {
                InputEvent::Change => list.on_typed(cx),
                InputEvent::Blur => list.close(window, cx),
                _ => {}
            });
            let known = match &from {
                ChoicesFrom::Type(rows) => Some(Choices { rows: rows.clone(), has_more: false }),
                _ => None,
            };
            let session = known.is_none().then(|| backend.session(source, window, cx, Self::on_event));
            let mut list = Self {
                grid: grid.downgrade(),
                columns,
                current,
                takes_null,
                from,
                session,
                search,
                answer: known.map(|choices| Answer { search: String::new(), choices }),
                asked: None,
                pause: None,
                error: None,
                lines: Vec::new(),
                selected: 0,
                room: 1,
                scroll: UniformListScrollHandle::new(),
                _typed: typed,
            };
            list.show(Some(list.current.clone()), cx);
            list.ask(cx);
            list
        });
        let focus = list.read(cx).search.focus_handle(cx);
        grid.update(cx, |grid, cx| grid.open_below(list.into(), cx));
        // A menu that has opened the list first gives the focus back to the grid.
        window.defer(cx, move |window, cx| focus.focus(window, cx));
    }

    fn typed(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_owned()
    }

    fn on_typed(&mut self, cx: &mut Context<Self>) {
        self.show(None, cx);
        let typed = self.typed(cx);
        let is_known = self.answer.as_ref().is_some_and(|answer| answer.covers(&typed));
        self.pause = (!is_known).then(|| {
            cx.spawn(async move |list, cx| {
                cx.background_executor().timer(PAUSE).await;
                let _ = list.update(cx, |list, cx| {
                    list.pause = None;
                    list.ask(cx);
                });
            })
        });
    }

    /// Asks the server for what the user looks for, unless it is known. There is one question at a time.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let typed = self.typed(cx);
        let Some(session) = &self.session else { return };
        if self.answer.as_ref().is_some_and(|answer| answer.covers(&typed)) {
            return;
        }
        match &self.asked {
            None => {
                session.send(Command::FindChoices { from: self.from.clone(), search: typed.clone() });
                (self.asked, self.error) = (Some(typed), None);
                cx.notify();
            }
            // The first rows come fast, and stopping them would also stop the connecting.
            Some(asked) if asked.is_empty() || *asked == typed => {}
            // The next question follows when this one has ended.
            Some(_) => session.cancel(),
        }
    }

    fn on_event(&mut self, event: Event, _: &mut Window, cx: &mut Context<Self>) {
        let Event::ChoicesFound(result) = event else { return };
        let Some(search) = self.asked.take() else { return };
        cx.notify();
        let typed = self.typed(cx);
        match result {
            Err(error) if search == typed => return self.error = Some(error.message),
            // The user has typed more by now, but some of these rows can still fit.
            Ok(choices) if typed.starts_with(&search) => {
                let selected = self.lines.get(self.selected).cloned();
                let selected = selected.or_else(|| typed.is_empty().then(|| self.current.clone()));
                self.answer = Some(Answer { search, choices });
                self.show(selected, cx);
            }
            _ => {}
        }
        if self.pause.is_none() {
            self.ask(cx);
        }
    }

    /// Shows what is known and fits to the typed text. Without a line to select, it is the first one with a value.
    fn show(&mut self, selected: Option<Line>, cx: &mut Context<Self>) {
        let Some(Answer { search, choices }) = &self.answer else { return };
        let typed = self.typed(cx);
        let small = typed.to_lowercase();
        // The server knows better than this which letters are the same.
        let is_found = |choice: &&Choice| {
            let text = format!("{} {}", choice.values.join(" "), choice.note).to_lowercase();
            typed == *search || small.split_whitespace().all(|word| text.contains(word))
        };
        let null = (self.takes_null && "null".starts_with(&small)).then_some(Line::Null);
        let rows = choices.rows.iter().filter(is_found).cloned().map(Line::Row);
        self.lines = null.into_iter().chain(rows).collect();
        let same = |line: &Line| selected.as_ref().is_some_and(|selected| selected.values() == line.values());
        let first = || self.lines.iter().position(|line| matches!(line, Line::Row(_)));
        self.selected = self.lines.iter().position(same).or_else(first).unwrap_or(0);
        self.room = self.room.max(self.lines.len()).min(MOST_LINES);
        self.scroll.scroll_to_item(self.selected, ScrollStrategy::Center);
        cx.notify();
    }

    fn on_step(&mut self, key: &Key, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = key.step(self.selected, self.lines.len());
        self.scroll.scroll_to_item(self.selected, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.lines.get(index) else { return };
        let texts = line.values().map(|values| self.columns.iter().copied().zip(values.iter().cloned()));
        let texts = texts.map(Iterator::collect::<Vec<_>>);
        let _ = self.grid.update(cx, |grid, cx| match texts {
            Some(texts) => grid.pick(&texts, window, cx),
            None => grid.pick_null(window, cx),
        });
    }

    /// The focus goes back to the grid, unless the user has already moved it elsewhere.
    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        let has_focus = self.search.focus_handle(cx).is_focused(window);
        let _ = self.grid.update(cx, |grid, cx| match has_focus {
            _ if !grid.is_open_below(cx) => {}
            true => grid.cancel_edit(window, cx),
            false => grid.commit(cx),
        });
    }

    fn line(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let (value, note): (SharedString, _) = match &self.lines[index] {
            Line::Null => (settings(cx).display.nulls.text().into(), SharedString::default()),
            Line::Row(choice) => (one_line(&choice.values.join(", ")), one_line(&choice.note)),
        };
        let is_null = matches!(self.lines[index], Line::Null);
        let label = if note.is_empty() { value.clone() } else { format!("{value} {note}").into() };
        let has_note = !note.is_empty();
        search_row(index, label, index == self.selected, cx)
            .on_click(cx.listener(move |list, _, window, cx| list.pick(index, window, cx)))
            .child(
                div()
                    .truncate()
                    .font_family(code_font(cx))
                    .when(is_null, |value| value.text_color(colors.text_faint))
                    .when(has_note, |value| value.flex_none().max_w(relative(0.5)))
                    .child(value),
            )
            .when(has_note, |row| {
                row.child(div().flex_1().min_w_0().truncate().text_color(colors.text_muted).child(note))
            })
    }
}

impl Render for ChoiceList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let is_waiting = self.asked.is_some() || self.pause.is_some();
        let field = text_field(&self.search)
            .aria_label(tr!("Search"))
            .with_size(Size::Small)
            .prefix(Icon::new(IconName::Search).size(dp(14.)).text_color(colors.text_muted))
            .when(is_waiting, |field| field.suffix(spinner(cx)));
        let lines = cx
            .processor(|list, range: Range<usize>, _, cx| range.map(|index| list.line(index, cx)).collect::<Vec<_>>());
        let lines = uniform_list("lines", self.lines.len(), lines).track_scroll(&self.scroll).size_full();
        let is_empty = self.lines.is_empty() && !is_waiting;
        let empty = is_empty.then(|| small_text(tr!("Nothing found"), colors.text_muted).px(dp(8.)));
        let lines =
            div().h(ROW_HEIGHT * self.room as f32).children(empty).child(lines).vertical_scrollbar(&self.scroll);
        let part = self.answer.as_ref().map(|answer| &answer.choices).filter(|choices| choices.has_more);
        let more = part.map(|choices| {
            small_text(tr!("First {count} rows", count = choices.rows.len()), colors.text_muted).px(dp(8.))
        });
        v_flex()
            .key_context("ChoiceList SearchList")
            .on_action(cx.listener(Self::on_step))
            .on_action(cx.listener(|list, _: &Pick, window, cx| list.pick(list.selected, window, cx)))
            // The click can also be for the cell, which then closes the list by itself.
            .on_mouse_down_out(cx.listener(|_, _, window, cx| {
                cx.defer_in(window, |list, window, cx| list.close(window, cx));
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
            .child(field)
            .children(self.error.clone().map(|error| error_bar(error, cx)))
            .when(self.error.is_none() || !self.lines.is_empty(), |list| list.child(lines))
            .children(more)
    }
}
