//! Ways to give the tabs more room, or to show them to others.

use gpui_kit::{Context, Window, assets::IconName, component::button::Button};
use ripgrip_db::{Panel, PanelLayout};

use crate::{
    app::{
        MainWindow,
        commands::{FocusMode, FullScreen, Present},
    },
    language::tr,
    theme,
    widgets::icon_button,
};

/// Nothing but the tabs is shown.
pub struct Focused {
    /// The panels that come back afterwards.
    panels: Vec<Panel>,
    /// The user shows the screen to others, so everything is larger too.
    presents: bool,
    /// The window was not in full screen before.
    leaves_full_screen: bool,
}

impl MainWindow {
    pub(super) fn on_full_screen(&mut self, _: &FullScreen, window: &mut Window, _: &mut Context<Self>) {
        window.toggle_fullscreen();
    }

    pub(super) fn on_focus_mode(&mut self, _: &FocusMode, window: &mut Window, cx: &mut Context<Self>) {
        match self.focused {
            Some(_) => self.leave_mode(window, cx),
            None => self.enter_mode(false, window, cx),
        }
    }

    pub(super) fn on_present(&mut self, _: &Present, window: &mut Window, cx: &mut Context<Self>) {
        let presents = self.focused.as_ref().is_some_and(|mode| mode.presents);
        self.leave_mode(window, cx);
        if !presents {
            self.enter_mode(true, window, cx);
        }
    }

    fn enter_mode(&mut self, presents: bool, window: &mut Window, cx: &mut Context<Self>) {
        let panels = self.panels.open_panels();
        panels.iter().for_each(|panel| self.panels.close(*panel));
        let leaves_full_screen = presents && !window.is_fullscreen();
        if leaves_full_screen {
            window.toggle_fullscreen();
        }
        if presents {
            theme::present(true, cx);
        }
        self.focused = Some(Focused { panels, presents, leaves_full_screen });
        self.after_panels(window, cx);
    }

    fn leave_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mode) = self.focused.take() else { return };
        mode.panels.into_iter().for_each(|panel| self.panels.open(panel));
        if mode.leaves_full_screen && window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        if mode.presents {
            theme::present(false, cx);
        }
        cx.notify();
    }

    /// The panels as they are without such a mode, which ends together with the app.
    pub(super) fn panels_to_save(&self) -> PanelLayout {
        let mut panels = self.panels.clone();
        if let Some(mode) = &self.focused {
            mode.panels.iter().for_each(|panel| panels.open(*panel));
        }
        panels
    }

    /// The way back, for those who do not remember how they came here.
    pub(super) fn leave_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        let label = match self.focused.as_ref()?.presents {
            true => tr!("Leave Presentation Mode"),
            false => tr!("Leave Focus Mode"),
        };
        let button = icon_button(IconName::Minimize, label, true, cx);
        Some(button.on_click(cx.listener(|app, _, window, cx| app.leave_mode(window, cx))))
    }
}
