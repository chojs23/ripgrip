//! The window with all data sources.

use super::*;

#[test]
fn several_data_sources_are_changed_in_one_window() {
    let mut app = Driver::open_files(&[("archive", SHOP), ("crm", SHOP), ("shop", SHOP)]);
    app.until_role(Role::TreeItem, "crm");
    app.choose_in_menu(Role::TreeItem, "crm", "Properties…");
    app.until_label("Data Sources");
    app.click_role(Role::MultilineTextInput, "Comment");
    app.type_text("Ask Ada first");
    app.click_role(Role::ListItem, "shop");
    app.click_field("Name");
    app.key("secondary-a");
    app.type_text("store");
    app.click_role(Role::Tab, "Options");
    app.click_role(Role::CheckBox, "Read-only");
    app.screenshot("sources");
    app.click("Apply");

    // The page stays the same, which makes it easy to compare.
    app.click_role(Role::ListItem, "store");
    app.key("up");
    app.key("ctrl-p");
    app.click_role(Role::CheckBox, "Read-only");
    app.click_role(Role::Button, "Duplicate");
    app.until_role(Role::ListItem, "archive [2]");
    app.screenshot("sources copy");
    app.click("OK");
    app.until_role(Role::TreeItem, "archive [2]");

    let sources = Store::new(app.folder.path()).load_sources().unwrap();
    let facts = |source: &DataSource| (source.name.clone(), source.read_only, source.comment.clone());
    let expected =
        [("archive", true, ""), ("crm", false, "Ask Ada first"), ("store", true, ""), ("archive [2]", true, "")];
    let expected = expected.map(|(name, read_only, comment)| (name.to_owned(), read_only, comment.to_owned()));
    assert_eq!(sources.iter().map(facts).collect::<Vec<_>>(), expected);
}

#[test]
fn a_pasted_url_fills_in_a_data_source() {
    let mut app = Driver::start(tempfile::tempdir().unwrap());
    app.click("New Data Source");
    app.click("PostgreSQL");
    app.click_field("URL");
    app.key("secondary-a");
    let url = "jdbc:mysql://neo:se%40cret@db.example.com:3307/shop?sslMode=REQUIRED&connectTimeout=5";
    app.act(|_, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(url.into())));
    app.key("secondary-v");
    app.until_label("Not used: connectTimeout");
    app.screenshot("sources url");
    assert_eq!(app.copy_all(), "mysql://neo@db.example.com:3307/shop");
    app.click("OK");
    app.until_role(Role::TreeItem, "shop@db.example.com");

    let source = Store::new(app.folder.path()).load_sources().unwrap().remove(0);
    assert_eq!((source.engine, source.tls), (Engine::Mysql, ripgrip_db::TlsMode::Require));
    assert_eq!((&*source.user, &*source.host, source.port), ("neo", "db.example.com", 3307));
}

#[test]
fn consoles_start_with_the_transactions_of_their_data_source() {
    let mut app = Driver::open();
    app.choose_in_menu(Role::TreeItem, "shop", "New Query Console");
    app.until_label("Tx: Auto");
    app.choose_in_menu(Role::TreeItem, "shop", "Properties…");
    app.click_role(Role::Tab, "Options");
    app.click("Transactions");
    app.click_role(Role::MenuItem, "Tx: Manual");
    app.screenshot("sources options");
    app.click("OK");
    // Also those that are open.
    app.until_label("Tx: Manual");
    app.choose_in_menu(Role::TreeItem, "shop", "New Query Console");
    app.until_role(Role::Tab, "console_1");
    app.type_text("DELETE FROM orders WHERE id = 1");
    app.key("secondary-enter");
    app.until("Commit", |window| {
        window.find_all_by_label("Commit").into_iter().find(|e| e.visible() && e.disabled() != Some(true))
    });

    // What is not committed yet stays the decision of the user.
    app.choose_in_menu(Role::TreeItem, "shop", "Properties…");
    app.click_role(Role::Tab, "Options");
    app.click("Transactions");
    app.click_role(Role::MenuItem, "Tx: Auto");
    app.click("OK");
    app.click_role(Role::Tab, "console");
    app.until_label("Tx: Auto");
    app.click_role(Role::Tab, "console_1");
    app.until_label("Tx: Manual");
}
