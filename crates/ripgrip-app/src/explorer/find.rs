//! Two ways to find something by its name. The filter above the tree only leaves what leads to a match, and finds
//! everything that is loaded. Typing in the tree goes to the next visible line with these letters, and hides nothing.

use std::ops::Range;

use gpui_kit::{
    App, Context, Entity, Focusable as _, KeyDownEvent, ScrollStrategy, Subscription, Window,
    assets::IconName,
    component::{
        Icon, Sizable as _, Size,
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::{FluentBuilder as _, *},
};

use super::{
    Explorer,
    tree::{Node, Target},
};
use crate::{
    keys::bind,
    language::tr,
    theme::{dp, palette},
    widgets::{small_text, text_field},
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
    // These have to come before the keys of the field. The filter has the same ones.
    let field = Some("ExplorerFind > Input");
    bind("up", Key::Previous, field, cx);
    bind("down", Key::Next, field, cx);
    bind("escape", Key::End, field, cx);
    bind("secondary-f", super::Key::Filter, field, cx);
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

/// What the user is looking for.
pub(super) struct Wanted {
    /// In small letters.
    text: String,
    /// The filter is not about folders such as `tables`.
    only_names: bool,
}

impl Wanted {
    /// Where it is in the label of a line.
    pub(super) fn place_in(&self, node: &Node) -> Option<Range<usize>> {
        let is_name = !matches!(node.target, Target::Folder | Target::Tables(_));
        let counts = node.target != Target::Message && (is_name || !self.only_names);
        if self.text.is_empty() || !counts || !node.label.to_lowercase().contains(&self.text) {
            return None;
        }
        // Small letters can take more or fewer bytes than the ones in the label.
        let end_from = |start: usize| {
            let mut read = String::new();
            for (at, letter) in node.label[start..].char_indices() {
                read.extend(letter.to_lowercase());
                if read.starts_with(&self.text) {
                    return Some(start + at + letter.len_utf8());
                }
                if !self.text.starts_with(&read) {
                    break;
                }
            }
            None
        };
        node.label.char_indices().find_map(|(start, _)| Some(start..end_from(start)?))
    }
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
        let mut filter = self.filter.read(cx).value().to_string();
        if !filter.is_empty() {
            filter.push_str(text);
            self.filter.update(cx, |field, cx| field.set_value(filter, window, cx));
            self.filter.focus_handle(cx).focus(window, cx);
            return self.filter_changed(cx);
        }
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
            Key::End if self.find.is_some() => self.end_find(window, cx),
            Key::End => {
                self.clear_filter(window, cx);
                self.focus.focus(window, cx);
            }
        }
    }

    pub(super) fn filter_text(&self, cx: &App) -> String {
        self.filter.read(cx).value().trim().to_lowercase()
    }

    /// Goes on in the filter, with what the user has typed in the tree so far.
    pub(super) fn enter_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(typed) = self.find.take().map(|find| find.field.read(cx).value()) {
            self.filter.update(cx, |filter, cx| filter.set_value(typed, window, cx));
            self.filter_changed(cx);
        }
        self.filter.update(cx, |filter, cx| {
            let all = 0..filter.value().len();
            filter.set_selected_range(all, cx);
        });
        self.filter.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn on_filter(&mut self, _: Entity<InputState>, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::Change => self.filter_changed(cx),
            InputEvent::PressEnter { .. } => {
                if let Some(index) = self.selected_index() {
                    let node = self.nodes[index].clone();
                    self.activate(&node, cx);
                }
            }
            InputEvent::Focus | InputEvent::Blur => cx.notify(),
        }
    }

    fn filter_changed(&mut self, cx: &mut Context<Self>) {
        self.flipped.clear();
        if self.filter_text(cx).is_empty() {
            return self.leave_filter(cx);
        }
        self.rebuild(cx);
        if !self.nodes.is_empty() {
            self.go_to_match(Step::Stay, cx);
        }
        cx.notify();
    }

    pub(super) fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.filter.read(cx).value().is_empty() {
            self.filter.update(cx, |filter, cx| filter.set_value("", window, cx));
            self.leave_filter(cx);
        }
    }

    /// Everything is back. What the user has found stays in view.
    fn leave_filter(&mut self, cx: &mut Context<Self>) {
        self.flipped.clear();
        if let Some(index) = self.selected_index() {
            let mut depth = self.nodes[index].depth;
            for node in self.nodes[..index].iter().rev() {
                if node.depth < depth {
                    depth = node.depth;
                    self.expanded.insert(node.id);
                }
            }
        }
        self.rebuild(cx);
        if let Some(index) = self.selected_index() {
            self.scroll.scroll_to_item(index, ScrollStrategy::Center);
            self.show_start(cx);
        }
        cx.notify();
    }

    pub(super) fn wanted(&self, cx: &App) -> Option<Wanted> {
        match &self.find {
            Some(find) => Some(Wanted { text: find.text(cx), only_names: false }),
            None => Some(Wanted { text: self.filter_text(cx), only_names: true }),
        }
        .filter(|wanted| !wanted.text.is_empty())
    }

    fn go_to_match(&mut self, step: Step, cx: &mut Context<Self>) {
        let Some(wanted) = self.wanted(cx) else { return cx.notify() };
        let (count, start) = (self.nodes.len(), self.selected_index().unwrap_or(0));
        // Goes around, back to where it has started.
        let place = |offset: usize| match step {
            Step::Stay => (start + offset) % count,
            Step::On => (start + offset + 1) % count,
            Step::Back => (start + count - offset - 1) % count,
        };
        if let Some(index) = (0..count).map(place).find(|index| wanted.place_in(&self.nodes[*index]).is_some()) {
            self.select(index, cx);
            self.show_start(cx);
        }
        cx.notify();
    }

    /// The filter, or the field for what the user types in the tree.
    pub(super) fn search_field(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let field = match &self.find {
            Some(find) => text_field(&find.field).aria_label(tr!("Find in Explorer")),
            None => text_field(&self.filter).aria_label(tr!("Filter")),
        };
        let result = self.wanted(cx).map(|wanted| {
            let count = self.nodes.iter().filter(|node| wanted.place_in(node).is_some()).count();
            let (text, color) = match count {
                0 => (tr!("Not found").to_owned(), colors.danger),
                _ => (count.to_string(), colors.text_muted),
            };
            small_text(text, color)
        });
        let field = field
            .with_size(Size::Small)
            .prefix(Icon::new(IconName::Search).size(dp(14.)).text_color(colors.text_muted))
            .when_some(result, Input::suffix);
        let field = div().child(field).key_context(CONTEXT).on_action(cx.listener(Self::on_find_key));
        field.on_action(cx.listener(|explorer, key: &super::Key, window, cx| {
            if *key == super::Key::Filter {
                explorer.enter_filter(window, cx);
            }
        }))
    }
}

#[derive(Clone, Copy)]
enum Step {
    /// The selected line is fine if it matches.
    Stay,
    On,
    Back,
}
