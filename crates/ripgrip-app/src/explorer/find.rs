//! Typing in the tree goes to the next line with these letters. The filter above the tree is for
//! tables only and hides the rest, while this finds every visible line and changes nothing.

use gpui_kit::{
    App, Context, Entity, Focusable as _, KeyDownEvent, Subscription, Window,
    assets::IconName,
    component::{
        Icon, Sizable as _, Size,
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::*,
};

use super::{
    Explorer,
    tree::{Node, Target},
};
use crate::{
    keys::bind,
    language::tr,
    theme::{dp, palette},
    widgets::small_text,
};

const CONTEXT: &str = "ExplorerFind";

#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = explorer_find, no_json)]
enum Key {
    Previous,
    Next,
    End,
}

pub(super) fn bind_keys(cx: &mut App) {
    // These have to come before the keys of the field.
    let field = Some("ExplorerFind > Input");
    bind("up", Key::Previous, field, cx);
    bind("down", Key::Next, field, cx);
    bind("escape", Key::End, field, cx);
}

pub(super) struct Find {
    field: Entity<InputState>,
    _events: Subscription,
}

impl Find {
    fn text(&self, cx: &App) -> String {
        self.field.read(cx).value().trim().to_lowercase()
    }
}

fn matches(node: &Node, text: &str) -> bool {
    node.target != Target::Message && node.label.to_lowercase().contains(text)
}

impl Explorer {
    /// Opens the field for the first letter.
    pub(super) fn on_letter(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (key, modifiers) = (&event.keystroke, event.keystroke.modifiers);
        let has_command = modifiers.control || modifiers.platform;
        let is_text = |text: &&String| text.chars().all(|letter| !letter.is_control() && !letter.is_whitespace());
        let Some(text) = key.key_char.as_ref().filter(is_text).filter(|text| !text.is_empty() && !has_command) else {
            return;
        };
        if !self.focus.is_focused(window) {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        let (text, end) = (text.clone(), text.len());
        let field = cx.new(|cx| {
            let mut field = InputState::new(window, cx).default_value(text);
            field.set_selected_range(end..end, cx);
            field
        });
        field.focus_handle(cx).focus(window, cx);
        let events = cx.subscribe_in(&field, window, |explorer, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => explorer.go_to_match(Step::Stay, cx),
            InputEvent::PressEnter { .. } => {
                explorer.end_find(window, cx);
                if let Some(index) = explorer.selected_index() {
                    let node = explorer.nodes[index].clone();
                    explorer.activate(&node, cx);
                }
            }
            InputEvent::Blur => {
                explorer.find = None;
                cx.notify();
            }
            InputEvent::Focus => {}
        });
        self.find = Some(Find { field, _events: events });
        self.go_to_match(Step::Stay, cx);
    }

    fn end_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn on_find_key(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        match key {
            Key::Previous => self.go_to_match(Step::Back, cx),
            Key::Next => self.go_to_match(Step::On, cx),
            Key::End => self.end_find(window, cx),
        }
    }

    fn go_to_match(&mut self, step: Step, cx: &mut Context<Self>) {
        let Some(text) = self.find.as_ref().map(|find| find.text(cx)) else { return };
        let (count, start) = (self.nodes.len(), self.selected_index().unwrap_or(0));
        // Goes around, back to where it has started.
        let place = |offset: usize| match step {
            Step::Stay => (start + offset) % count,
            Step::On => (start + offset + 1) % count,
            Step::Back => (start + count - offset - 1) % count,
        };
        if let Some(index) = (0..count).map(place).find(|index| matches(&self.nodes[*index], &text)) {
            self.select(index, cx);
            self.show_start(cx);
        }
        cx.notify();
    }

    /// The field, which takes the place of the filter.
    pub(super) fn find_field(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let find = self.find.as_ref()?;
        let (text, colors) = (find.text(cx), palette(cx));
        let count = self.nodes.iter().filter(|node| matches(node, &text)).count();
        let color = if count == 0 { colors.danger } else { colors.text_muted };
        let result = if count == 0 { tr!("Not found").into() } else { count.to_string() };
        let field = Input::new(&find.field).aria_label(tr!("Find in Explorer")).with_size(Size::Small);
        let field = field
            .prefix(Icon::new(IconName::Search).size(dp(14.)).text_color(colors.text_muted))
            .suffix(small_text(result, color));
        Some(div().child(field).key_context(CONTEXT).on_action(cx.listener(Self::on_find_key)))
    }
}

#[derive(Clone, Copy)]
enum Step {
    /// The selected line is fine if it matches.
    Stay,
    On,
    Back,
}
