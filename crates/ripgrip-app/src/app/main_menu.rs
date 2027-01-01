//! The menus of the app behind one button, where the system has no menu bar at the top of the screen.

use gpui_kit::{
    Anchor, ClickEvent, Context, DismissEvent, Entity, FocusHandle, Focusable as _, Menu, MouseButton, OwnedMenuItem,
    Window, anchored,
    assets::IconName,
    component::{
        Selectable as _,
        menu::{PopupMenu, PopupMenuItem},
    },
    deferred, div,
    prelude::*,
    px,
};

use crate::{
    app::{
        MainWindow,
        commands::{OpenMenu, menus},
    },
    language::tr,
    widgets::{icon_button, tall_menu},
};

/// The open menu.
pub struct MainMenu {
    menu: Entity<PopupMenu>,
    /// Where the user was before. The commands are for that place.
    focus: FocusHandle,
}

impl MainWindow {
    pub(super) fn on_open_menu(&mut self, _: &OpenMenu, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_menu {
            self.toggle_menu(window, cx);
        }
    }

    pub(super) fn menu_button(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let press = cx.listener(|app, _, window, cx| {
            // The focus has to stay where it is.
            window.prevent_default();
            cx.stop_propagation();
            app.toggle_menu(window, cx);
        });
        // A screen reader and the keyboard press the button without the mouse.
        let click = cx.listener(|app, click: &ClickEvent, window, cx| {
            if !matches!(click, ClickEvent::Mouse(_)) {
                app.toggle_menu(window, cx);
            }
        });
        let button = icon_button(IconName::Menu, tr!("Menu"), true, cx)
            .tooltip_with_action(tr!("Menu"), &OpenMenu, Some("MainWindow"))
            .open(self.main_menu.is_some())
            .on_mouse_down(MouseButton::Left, press)
            .on_click(click);
        let menu = self.main_menu.as_ref().map(|open| {
            let place = anchored().anchor(Anchor::TopLeft).snap_to_window_with_margin(px(8.));
            deferred(place.child(div().occlude().top_1().child(open.menu.clone())))
        });
        self.has_menu.then(|| div().flex_none().child(button).children(menu))
    }

    fn toggle_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if let Some(open) = self.main_menu.take() {
            return open.focus.focus(window, cx);
        }
        let focus = window.focused(cx).unwrap_or_else(|| self.focus.clone());
        let menu = PopupMenu::build(window, cx, |menu, window, cx| {
            let menu = menu.accessibility_label(tr!("Menu")).action_context(focus.clone());
            let entries = menus().into_iter().map(|menu| OwnedMenuItem::Submenu(Menu::owned(menu)));
            entries.fold(menu, |menu, entry| with_entry(menu, &entry, window, cx))
        });
        menu.focus_handle(cx).focus(window, cx);
        cx.subscribe(&menu, |app, _, _: &DismissEvent, cx| {
            app.main_menu = None;
            cx.notify();
        })
        .detach();
        self.main_menu = Some(MainMenu { menu, focus });
    }
}

fn with_entry(menu: PopupMenu, entry: &OwnedMenuItem, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    match entry {
        OwnedMenuItem::Action { name, action, .. } => {
            menu.item(PopupMenuItem::new(name.clone()).action(action.boxed_clone()))
        }
        OwnedMenuItem::Submenu(below) => {
            let entries = below.items.clone();
            menu.submenu(below.name.clone(), window, cx, move |menu, window, cx| {
                let menu = tall_menu(menu, window);
                entries.iter().fold(menu, |menu, entry| with_entry(menu, entry, window, cx))
            })
        }
        OwnedMenuItem::Separator => menu.separator(),
        // Only macOS has these.
        OwnedMenuItem::SystemMenu(_) => menu,
    }
}
