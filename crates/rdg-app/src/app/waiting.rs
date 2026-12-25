//! The place of a tab that is not there yet.

use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, Render, Subscription, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{Icon, button::Button, h_flex, v_flex},
    div,
    prelude::*,
};
use rdg_db::{DataSource, SavedTab};

use crate::{
    language::tr,
    theme::{dp, palette},
    widgets::{small_text, spinner},
    workspace::Workspace,
};

/// A tab from the last run that nobody has looked at yet, or whose table is still being looked
/// up. It connects to nothing by itself, so that a start with many tabs does not open as many
/// connections.
pub struct WaitingTab {
    source: DataSource,
    pub saved: SavedTab,
    /// Why it cannot be opened.
    pub error: Option<String>,
    focus: FocusHandle,
    _workspace_changed: Subscription,
}

/// The user wants to try it again after an error.
pub struct TryAgain;

impl EventEmitter<TryAgain> for WaitingTab {}

impl Focusable for WaitingTab {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl WaitingTab {
    pub fn new(source: DataSource, saved: SavedTab, workspace: &Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let follow = cx.observe(workspace, |tab, workspace, cx| {
            if let Some(source) = workspace.read(cx).source(tab.source.id) {
                tab.source = source.clone();
            }
        });
        Self { source, saved, error: None, focus: cx.focus_handle(), _workspace_changed: follow }
    }

    pub fn source(&self) -> &DataSource {
        &self.source
    }
}

impl Render for WaitingTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let content = v_flex().track_focus(&self.focus).size_full().items_center().justify_center().gap(dp(12.));
        let Some(error) = &self.error else {
            let text = tr!("Reading the structure of {source}…", source = self.source.title());
            return content.child(h_flex().gap(dp(8.)).child(spinner(cx)).child(small_text(text, colors.text_muted)));
        };
        let icon = Icon::new(IconName::CircleAlert).size(dp(15.)).flex_none().text_color(colors.danger);
        let text = div().id("error").aria_label(error.clone()).test_support().child(error.clone());
        let message = h_flex().max_w(dp(560.)).gap(dp(8.)).child(icon).child(text);
        let retry =
            Button::new("try-again").label(tr!("Try Again")).on_click(cx.listener(|_, _, _, cx| cx.emit(TryAgain)));
        content.child(message).child(retry)
    }
}
