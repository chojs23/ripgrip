//! Ways to a place without the mouse.

use gpui_kit::{InputEvent as _, Modifiers, ModifiersChangedEvent};

use super::*;

impl Driver {
    pub fn hold(&mut self, modifiers: Modifiers) {
        let event = ModifiersChangedEvent { modifiers, ..Default::default() };
        self.act(|window, cx| window.dispatch_event(event.to_platform_input(), cx));
    }

    /// The tab that the user is in.
    fn tab(&mut self) -> String {
        let is_active = |tab: &ElementSnapshot| tab.selected() == Some(true);
        let active = self.act(|window, _| window.find_all_by_role(Role::Tab).into_iter().find(is_active));
        active.and_then(|tab| tab.label().map(str::to_owned)).expect("a tab is open")
    }

    fn selected_tree_item(&mut self) -> String {
        self.until("a selected line in the explorer", |window| {
            let mut items = window.find_all_by_role(Role::TreeItem).into_iter();
            items.find(|item| item.selected() == Some(true)).and_then(|item| item.label().map(str::to_owned))
        })
    }
}

#[test]
fn columns_and_commands_are_found_by_name() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");

    app.key("secondary-p");
    app.type_text("customers city");
    app.until_role(Role::ListItem, "city");
    app.screenshot("go to column");
    app.key("enter");
    app.until_role(Role::Tab, "customers DDL");
    app.until("the column", |window| window.find_all_by_label("SQL").into_iter().find(|e| e.visible()));
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "city");

    app.key("secondary-shift-a");
    app.type_text("new console");
    app.screenshot("find command");
    app.key("enter");
    app.until_role(Role::Tab, "console");
}

#[test]
fn a_setting_is_found_by_name() {
    let select = "SELECT id, name, email FROM customers WHERE city = 'Seoul' AND name = 'Ada Park'";
    let mut app = Driver::open_editor(&format!("{select}|"));
    app.key("secondary-p");
    app.type_text("longest line");
    app.until_role(Role::ListItem, "Longest line");
    app.key("enter");
    app.screenshot("setting");
    app.click("Longest line");
    app.click_role(Role::MenuItem, "80");
    app.key("escape");
    app.key("secondary-alt-l");
    assert!(app.copy_all().contains('\n'));
}

#[test]
fn recent_tabs_are_one_key_away() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    for name in ["customers", "orders", "open_orders"] {
        app.open_tree_item(name);
        app.until_role(Role::Tab, name);
    }
    app.key("ctrl-tab");
    assert_eq!(app.tab(), "orders");

    app.hold(Modifiers::control());
    app.key("ctrl-tab");
    app.key("ctrl-tab");
    app.screenshot("switch tab");
    app.hold(Modifiers::none());
    assert_eq!(app.tab(), "customers");

    // The list has closed tabs, too, and is there after a restart.
    app.key("secondary-w");
    app.key("secondary-q");
    let mut app = Driver::start(app.folder);
    app.until_role(Role::Tab, "orders");
    app.key("secondary-e");
    app.type_text("cust");
    app.screenshot("recent");
    app.key("enter");
    app.until_role(Role::ColumnHeader, "vip");
}

#[test]
fn the_way_back_leads_through_tabs_and_texts() {
    let (back, forward) =
        if cfg!(target_os = "macos") { ("cmd-[", "cmd-]") } else { ("ctrl-alt-left", "ctrl-alt-right") };
    let line = if cfg!(target_os = "macos") { "cmd-l" } else { "ctrl-g" };
    let lines = "SELECT 1;\n".repeat(20);
    let mut app = Driver::open_editor(&format!("|{lines}"));
    app.type_text("/* top */ ");
    app.key(line);
    app.type_text("15:8");
    app.screenshot("go to line");
    app.key("enter");
    app.open_tree_item("orders");
    app.until_role(Role::ColumnHeader, "total");
    app.key(line);
    app.type_text("400");
    app.key("enter");
    app.key("secondary-c");
    assert_eq!(app.clipboard(), "400");

    app.key(back);
    assert_eq!(app.tab(), "console");
    app.type_text("4");
    app.key(back);
    app.type_text("/* back */ ");
    app.key(forward);
    app.key(forward);
    assert_eq!(app.tab(), "orders");
    app.key("secondary-shift-backspace");
    app.type_text("/* edit */ ");

    let text = app.copy_all();
    let lines = text.lines().collect::<Vec<_>>();
    assert_eq!(lines[0], "/* top */ /* back */ /* edit */ SELECT 1;");
    assert_eq!(lines[14], "SELECT 41;");
}

#[test]
fn the_explorer_shows_what_is_open() {
    let mut app = Driver::open_editor("SELECT * FROM customers| c");
    app.key("alt-f1");
    assert_eq!(app.selected_tree_item(), "customers");
    app.screenshot("select in explorer");
    app.key("escape");
    app.open_tree_item("open_orders");
    app.until_role(Role::ColumnHeader, "total");
    app.click_role(Role::Tab, "console");
    app.type_text(" ");
    app.click_role(Role::Tab, "open_orders");
    app.key("alt-f1");
    assert_eq!(app.selected_tree_item(), "open_orders");
}

#[test]
fn unused_tabs_make_room_and_the_one_used_last_comes_back() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.until_role(Role::TreeItem, "orders");
    app.click("Settings");
    app.click_role(Role::ListItem, "Tabs");
    for (setting, value) in [("Most open tabs", "5"), ("After closing a tab, show", "The one used last")] {
        app.click(setting);
        app.click_role(Role::MenuItem, value);
    }
    app.screenshot("tab settings");
    app.key("escape");

    for tab in ["customers", "orders", "open_orders"] {
        app.open_tree_item(tab);
        app.until_role(Role::Tab, tab);
    }
    for _ in 0..2 {
        app.click("New Query Console");
    }
    app.until_role(Role::Tab, "console_1");
    app.click_role(Role::Tab, "customers");
    app.click_role(Role::Tab, "console");
    app.click("New Query Console");
    let tabs = app.act(|window, _| {
        let tabs = window.find_all_by_role(Role::Tab).into_iter();
        tabs.filter_map(|tab| tab.label().map(str::to_owned)).collect::<Vec<_>>()
    });
    assert_eq!(tabs, ["customers", "open_orders", "console", "console_2", "console_1"]);

    app.key("secondary-w");
    assert_eq!(app.tab(), "console");
    app.key("secondary-w");
    assert_eq!(app.tab(), "customers");
}

#[test]
fn a_screen_reader_gets_the_texts_and_the_name_of_the_cell_in_edit() {
    let mut app = Driver::open();
    app.click("Settings");
    app.click_role(Role::ListItem, "Notifications");
    let help = "Shown while you are in another app";
    assert_eq!(app.until_role(Role::Label, help).value(), Some(help));
    app.key("escape");
    app.open_tree_item("shop");
    app.open_tree_item("customers");
    app.click_cell("name", 0, 2);
    app.until_role(Role::TextInput, "name");
}

#[test]
fn a_setting_from_the_search_of_the_app_is_in_view() {
    let mut app = Driver::open();
    app.key("secondary-p");
    app.type_text("statement templates");
    app.click_role(Role::ListItem, "Statement templates");
    app.until_role(Role::Button, "Edit Statement Templates");
    app.screenshot("setting in view");
}
