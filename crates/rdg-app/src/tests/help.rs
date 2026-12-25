use super::*;

#[test]
fn the_help_menu_tells_about_the_app_and_its_keys() {
    let mut app = Driver::open();
    app.click("Help");
    app.click_role(Role::MenuItem, "About ripgrip");
    app.until_label("Copy and Close");
    app.screenshot("about");
    app.click("Copy and Close");
    assert!(app.clipboard().starts_with("ripgrip\nVersion: 0.1.0"), "{}", app.clipboard());

    app.click("Help");
    app.click_role(Role::MenuItem, "Keyboard Shortcuts");
    app.until_label("Change Shortcuts…");
    app.screenshot("shortcuts");
    app.type_text("query console");
    app.screenshot("shortcuts-found");
    app.click("Change Shortcuts…");
    app.until_label("Find by Shortcut");
}
