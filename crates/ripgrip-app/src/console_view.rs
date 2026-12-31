//! A tab with a console or a file. The two sides of a split can show the same one: each has its
//! own editor, and the text, the session and the results belong to both.

use gpui_kit::{
    Action as _, App, Context, Entity, EntityId, FocusHandle, Focusable, Subscription, Window,
    component::{
        input::{Redo, Undo},
        v_flex,
    },
    div,
    prelude::*,
};

use crate::{console::ConsoleTab, editor::SqlEditor};

pub struct ConsoleView {
    pub console: Entity<ConsoleTab>,
    pub editor: Entity<SqlEditor>,
    _subscriptions: [Subscription; 2],
}

impl Focusable for ConsoleView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl ConsoleView {
    /// The first tab of a console.
    pub fn new(console: Entity<ConsoleTab>, cx: &mut Context<Self>) -> Self {
        let editor = console.read(cx).editor.clone();
        Self::with(console, editor, cx)
    }

    /// One more tab for a console that is open.
    pub fn again(console: Entity<ConsoleTab>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = console.update(cx, |console, cx| console.add_editor(window, cx));
        Self::with(console, editor, cx)
    }

    fn with(console: Entity<ConsoleTab>, editor: Entity<SqlEditor>, cx: &mut Context<Self>) -> Self {
        let subscriptions = [
            cx.observe(&console, |_, _, cx| cx.notify()),
            cx.on_release(|view, cx| {
                let editor = view.editor.entity_id();
                view.console.update(cx, |console, cx| console.close_editor(editor, cx));
            }),
        ];
        Self { console, editor, _subscriptions: subscriptions }
    }

    /// The buttons and the commands of the console are about this editor from now on.
    pub fn enter(&self, cx: &mut App) {
        let editor = self.editor.clone();
        self.console.update(cx, |console, cx| console.enter_editor(editor, cx));
    }

    /// Why closing this tab would lose something, although another one shows the same console.
    pub fn unsaved_below(&self, cx: &App) -> Option<String> {
        self.console.read(cx).unsaved_below(&self.editor, cx)
    }

    /// Takes back an edit where that is possible: only one of the editors knows all edits in their
    /// order.
    fn replay(&self, undo: bool, window: &mut Window, cx: &mut Context<Self>) {
        // A cell or a field in here has edits of its own.
        if !self.focus_handle(cx).is_focused(window) {
            return;
        }
        let own: EntityId = self.editor.entity_id();
        let Some(other) = self.console.read(cx).keeper_of_edits(own) else { return };
        let focus = other.focus_handle(cx);
        // The other tab can be behind another one, and then nothing reaches its editor.
        if !window.is_action_available_in(&Undo, &focus, cx) {
            return self.console.update(cx, |console, _| console.keeps_edits(own));
        }
        cx.stop_propagation();
        window.defer(cx, move |window, cx| {
            let action = if undo { Undo.boxed_clone() } else { Redo.boxed_clone() };
            focus.dispatch_action(&*action, window, cx);
        });
    }
}

impl Render for ConsoleView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let controls = self.console.update(cx, |console, cx| console.controls(cx));
        v_flex()
            .size_full()
            // This comes before the button below the pointer hears of it.
            .capture_any_mouse_down(cx.listener(|view, _, _, cx| view.enter(cx)))
            .capture_action(cx.listener(|view, _: &Undo, window, cx| view.replay(true, window, cx)))
            .capture_action(cx.listener(|view, _: &Redo, window, cx| view.replay(false, window, cx)))
            .child(div().flex_1().min_h_0().child(self.editor.clone()))
            // Between the SQL and what comes of it.
            .child(controls)
    }
}
