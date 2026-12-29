//! What lists below a search field have in common. The field keeps the focus, and the arrow
//! keys move the selection in the list.

use gpui_kit::{
    App, Role, SharedString,
    base::TestSupportExt as _,
    component::h_flex,
    prelude::{FluentBuilder as _, *},
};

use crate::{
    keys::bind,
    theme::{ROW_HEIGHT, dp, palette},
    widgets::Control,
};

pub const CONTEXT: &str = "SearchList";
/// The list of data sources, which has no field.
pub const SOURCES_CONTEXT: &str = "SourceList";

#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = search_list, no_json)]
pub enum Key {
    Previous,
    Next,
}

impl Key {
    /// The position after the key, in a list of this length.
    pub fn step(self, selected: usize, length: usize) -> usize {
        match self {
            Key::Previous => selected.saturating_sub(1),
            Key::Next => (selected + 1).min(length.saturating_sub(1)),
        }
    }
}

pub fn bind_keys(cx: &mut App) {
    // These have to come before the keys of the field.
    bind("up", Key::Previous, Some("SearchList > Input"), cx);
    bind("down", Key::Next, Some("SearchList > Input"), cx);
    bind("up", Key::Previous, Some(SOURCES_CONTEXT), cx);
    bind("down", Key::Next, Some(SOURCES_CONTEXT), cx);
}

/// One line of the list. The caller adds what is in it, and what a click does.
pub fn search_row(index: usize, label: SharedString, selected: bool, cx: &App) -> impl Control + use<> {
    let colors = palette(cx);
    h_flex()
        .id(("row", index))
        .role(Role::ListItem)
        .aria_label(label)
        .aria_selected(selected)
        .test_support()
        .w_full()
        .h(ROW_HEIGHT)
        // It keeps its height in a list that is too short for all lines.
        .flex_none()
        .px(dp(8.))
        .gap(dp(10.))
        .rounded(dp(5.))
        .map(|row| match selected {
            true => row.bg(colors.selected),
            false => row.hover(|style| style.bg(colors.hover)),
        })
}
