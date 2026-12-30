//! The fields for `WHERE` and `ORDER BY` above the rows of a table. They are a small editor, so that
//! they have the colours and the completion of a console.

use std::{cell::RefCell, rc::Rc};

use gpui_kit::{
    App, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable, Role, Subscription, Window, actions,
    component::{
        Sizable as _, Size, h_flex,
        input::{Editor, EditorState, Enter, InputEvent, MoveDown, MoveUp},
    },
    prelude::*,
};
use ripgrip_db::{DataSource, Engine, complete::Clause};
use uuid::Uuid;

use super::{
    AcceptCompletion, Choice, accept_completion, before_step, close_typed_list,
    highlight::{Folds, highlight},
    language::{Part, SqlLanguage},
    offer_completions, replace, step_through_list,
    stops::Stops,
    used::{self, Used},
};
use crate::{
    keys::bind,
    language::tr,
    theme::{TEXT, code_font, dp},
    widgets::text_menu,
    workspace::Workspace,
};

actions!(clause_field, [PreviousField]);

pub fn bind_keys(cx: &mut App) {
    // The editor would change the indentation.
    bind("shift-tab", PreviousField, Some("ClauseField > Input"), cx);
    used::bind_keys(cx);
}

pub struct ClauseField {
    pub(super) state: Entity<EditorState>,
    pub(super) language: SqlLanguage,
    label: &'static str,
    stops: Stops,
    pub(super) used: Used,
    _subscriptions: [Subscription; 2],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldEvent {
    /// The user has typed something.
    Changed,
    /// The user has pressed Enter, or picked a text that was used before.
    Applied,
    /// Something could not be saved.
    Failed(String),
}

impl EventEmitter<FieldEvent> for ClauseField {}

impl Focusable for ClauseField {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.focus_handle(cx)
    }
}

impl ClauseField {
    pub fn new(
        clause: Clause,
        text: &str,
        hint: String,
        (source, engine, schema, table): (Uuid, Engine, &str, &str),
        workspace: &Entity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let table = Rc::new(RefCell::new((schema.to_owned(), table.to_owned())));
        let part = Some(Part { clause, table });
        let language = SqlLanguage { part, ..SqlLanguage::new(workspace, source, engine) };
        let state = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .language("sql")
                .soft_wrap(false)
                .line_number(false)
                .folding(false)
                .searchable(false)
                .submit_on_enter(true)
                .scroll_beyond_last_line(Some(0))
                .placeholder(hint);
            highlight(&mut state, &language.engine, &language.script, &Folds::default(), cx);
            offer_completions(&mut state, &language, cx);
            state.set_value(text.to_owned(), window, cx);
            state
        });
        let events = cx.subscribe(&state, |field, _, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                field.follow_stops(cx);
                cx.emit(FieldEvent::Changed);
            }
            InputEvent::PressEnter { .. } => cx.emit(FieldEvent::Applied),
            _ => {}
        });
        let popup = cx.observe(&state, |field, state, cx| {
            let state = state.read(cx);
            field.language.popup_open.set(state.completion_menu_state().open);
            field.language.has_carets.set(state.selections().len() > 1);
        });
        let label = match (engine, clause) {
            (Engine::MongoDb, Clause::Filter) => "FIND",
            (Engine::MongoDb, Clause::Order) => "SORT",
            (_, Clause::Filter) => "WHERE",
            (_, Clause::Order) => "ORDER BY",
            (_, Clause::Value) => tr!("Expression"),
        };
        let (stops, used) = (Stops::default(), Used::new(cx));
        let mut field = Self { state, language, label, stops, used, _subscriptions: [events, popup] };
        field.read_used(cx);
        field
    }

    /// The keyword in front of the field.
    pub fn label(&self) -> &'static str {
        self.label
    }

    pub fn text(&self, cx: &App) -> String {
        self.state.read(cx).text().to_string()
    }

    pub fn set_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| state.set_value(text, window, cx));
    }

    /// The table has another name now.
    pub fn move_to(&self, schema: &str, table: &str) {
        if let Some(part) = &self.language.part {
            part.table.replace((schema.to_owned(), table.to_owned()));
        }
    }

    /// The field is about a table of another data source now.
    pub fn move_to_source(&mut self, source: &DataSource, schema: &str, table: &str, cx: &mut Context<Self>) {
        self.language.source.set(source.id);
        self.language.engine.set(source.engine);
        self.move_to(schema, table);
        self.read_used(cx);
        cx.notify();
    }

    /// Goes to the first place to fill in of what was completed, such as between the parentheses.
    fn follow_stops(&mut self, cx: &mut Context<Self>) {
        let (text, caret) = (self.text(cx), self.state.read(cx).cursor());
        self.stops.follow(&text, caret);
        let accepted = self.language.templates.borrow().accepted(&text);
        if let Some(places) = accepted {
            self.language.templates.take();
            if let Some(first) = self.stops.enter(text, places) {
                self.state.update(cx, |state, cx| state.set_selected_range(first, cx));
            }
        }
    }

    /// Tab takes the selected candidate, or goes to the next place to fill in. Without either, it
    /// leaves the field like any other.
    fn on_tab(&mut self, _: &AcceptCompletion, window: &mut Window, cx: &mut Context<Self>) {
        let was_typed = close_typed_list(&self.state, &self.language, cx);
        if accept_completion(&self.state, &self.language, window, cx) {
            return;
        }
        let caret = self.state.read(cx).cursor();
        match self.stops.next(caret) {
            Some((Some(edit), place)) => {
                self.state.update(cx, |state, cx| replace(state, edit, vec![place], window, cx));
            }
            Some((None, place)) => self.state.update(cx, |state, cx| state.set_selected_range(place, cx)),
            None if was_typed => {}
            None => window.focus_next(cx),
        }
    }

    /// The field has only one line.
    fn paste(state: &Entity<EditorState>, item: &ClipboardItem, window: &mut Window, cx: &mut App) -> bool {
        let Some(text) = item.text().filter(|text| text.contains(['\r', '\n'])) else { return false };
        let line = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" ");
        state.update(cx, |state, cx| state.replace(line, window, cx));
        true
    }
}

impl Render for ClauseField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (state, field) = (self.state.clone(), self.state.clone());
        h_flex()
            .key_context("SqlEditor ClauseField")
            .w_full()
            .on_action(cx.listener(Self::on_tab))
            .on_action(cx.listener(|_, _: &PreviousField, window, cx| window.focus_prev(cx)))
            .on_action(cx.listener(Self::show_used))
            .on_action(cx.listener(|field, choice: &Choice, window, cx| {
                step_through_list(&field.state, &field.language, *choice, window, cx);
            }))
            .capture_action(cx.listener(|field, _: &MoveUp, _, cx| before_step(&field.state, &field.language, cx)))
            .capture_action(cx.listener(|field, _: &MoveDown, _, cx| before_step(&field.state, &field.language, cx)))
            .capture_action(cx.listener(|field, enter: &Enter, _, cx| {
                close_typed_list(&field.state, &field.language, cx);
                // It would start a second line.
                if enter.shift {
                    cx.stop_propagation();
                    cx.emit(FieldEvent::Applied);
                }
            }))
            .child(
                Editor::new(&self.state)
                    .with_size(Size::XSmall)
                    .flex_1()
                    .min_w_0()
                    .h(dp(19.5))
                    .role(Role::TextInput)
                    .aria_label(self.label)
                    .appearance(false)
                    .font_family(code_font(cx))
                    .text_size(TEXT)
                    .context_menu(move |menu, _, cx| text_menu(menu, field.read(cx).context_menu_capabilities()))
                    .on_paste(move |item, window, cx| Self::paste(&state, item, window, cx)),
            )
            .children(self.used_button(cx))
    }
}
