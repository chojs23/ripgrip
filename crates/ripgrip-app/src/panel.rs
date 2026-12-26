//! What the panels around the tabs have in common.

use gpui_kit::{
    AnyElement, Context, Div, EventEmitter, FontWeight, assets::IconName, component::button::Button, div, prelude::*,
};
use ripgrip_db::Panel;

use crate::{
    action::Action,
    language::tr,
    theme::dp,
    widgets::{icon_button, toolbar},
};

pub fn title(panel: Panel) -> &'static str {
    match panel {
        Panel::Explorer => tr!("Database Explorer"),
        Panel::Files => tr!("Files"),
        Panel::Bookmarks => tr!("Bookmarks"),
        Panel::Structure => tr!("Structure"),
        Panel::Output => tr!("Database Output"),
        Panel::Problems => tr!("Problems"),
        Panel::Notifications => tr!("Notifications"),
    }
}

pub fn icon(panel: Panel) -> IconName {
    match panel {
        Panel::Explorer => IconName::Database,
        Panel::Files => IconName::Folder,
        Panel::Bookmarks => IconName::Bookmark,
        Panel::Structure => IconName::ListTree,
        Panel::Output => IconName::SquareTerminal,
        Panel::Problems => IconName::TriangleAlert,
        Panel::Notifications => IconName::Bell,
    }
}

pub fn hide_button<T: EventEmitter<Action>>(panel: Panel, cx: &mut Context<T>) -> Button {
    icon_button(IconName::Minus, tr!("Hide"), true, cx)
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(Action::HidePanel(panel))))
}

/// The title of a panel, its own buttons, and the one that hides it.
pub fn panel_bar<T: EventEmitter<Action>>(
    panel: Panel,
    buttons: impl IntoIterator<Item = AnyElement>,
    cx: &mut Context<T>,
) -> Div {
    let title = div().flex_1().min_w_0().truncate().pl(dp(4.)).font_weight(FontWeight::SEMIBOLD).child(title(panel));
    toolbar(cx).child(title).children(buttons).child(hide_button(panel, cx))
}
