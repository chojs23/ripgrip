//! The tree of the explorer, and what can be done with several of its lines.

use gpui_kit::{InputEvent as _, Modifiers, MouseDownEvent, MouseUpEvent};

use super::*;

impl Driver {
    /// Clicks a line while these keys are held.
    #[track_caller]
    fn click_with(&mut self, label: &str, modifiers: Modifiers) {
        let position = self.until_role(Role::TreeItem, label).bounds().center();
        self.act(|window, cx| {
            let (button, click_count) = (MouseButton::Left, 1);
            let down = MouseDownEvent { button, position, modifiers, click_count, ..Default::default() };
            window.dispatch_event(down.to_platform_input(), cx);
            window.render_frame(cx);
            let up = MouseUpEvent { button, position, modifiers, click_count };
            window.dispatch_event(up.to_platform_input(), cx);
            window.render_frame(cx);
        });
    }

    fn selected_lines(&mut self) -> Vec<String> {
        let items = self.act(|window, _| window.find_all_by_role(Role::TreeItem));
        let selected = items.into_iter().filter(|item| item.selected() == Some(true));
        selected.filter_map(|item| item.label().map(str::to_owned)).collect()
    }
}

#[test]
fn several_lines_are_selected_and_dropped_together() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.click_role(Role::TreeItem, "customers");
    app.key("shift-down");
    assert_eq!(app.selected_lines(), ["customers", "orders"]);
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "customers\norders");
    let secondary = app.act(|_, cx| Modifiers::secondary_key(cx));
    app.click_with("open_orders", secondary);
    assert_eq!(app.selected_lines(), ["customers", "orders", "open_orders"]);

    app.choose_in_menu(Role::TreeItem, "orders", "Drop…");
    app.until_label("Drop 3 objects");
    app.screenshot("drop several");
    // Everything goes before what it needs.
    app.click("Drop");
    app.until_label("3 objects dropped");
    assert_eq!(app.scalar("SELECT count(*) FROM sqlite_master"), "0");
}
