use super::*;

/// Roles belong to the whole server, so every run needs its own names.
#[test]
#[ignore = "needs the servers of compose.yaml"]
fn a_user_is_made_and_gets_a_right() {
    let mut app = Driver::open_postgres();
    let id = uuid::Uuid::new_v4().simple().to_string();
    let (schema, user) = (format!("rights_{id}"), format!("ada_{}", &id[..12]));
    // Folds the first database, as the schemas of other tests push the next one away.
    app.open_tree_item("ripgrip");
    app.open_tree_item("postgres");
    app.until_role(Role::TreeItem, "public");
    app.choose_in_menu(Role::TreeItem, "postgres", "New Schema…");
    app.until_label("New Schema in server / postgres");
    app.type_text(&schema);
    app.key("enter");
    app.until_role(Role::TreeItem, &schema);

    app.choose_in_menu(Role::TreeItem, "postgres", "Users and Roles…");
    app.until_role(Role::ListItem, "postgres");
    app.click("New User or Role");
    app.click_field("Name");
    app.type_text(&user);
    app.click_role(Role::PasswordInput, "Password");
    app.type_text("ripgrip-secret");
    app.click_role(Role::CheckBox, "Can create databases");
    app.click_role(Role::CheckBox, "pg_monitor");
    app.screenshot("new user");
    app.click("Apply");
    app.until_label("Users and roles changed");

    let query = |sql: &str| sql.replace("ada", &user).replace("shop", &schema);
    app.key("secondary-shift-l");
    app.until_role(Role::Tab, "console");
    app.type_text(&query(
        "SELECT rolcreatedb, pg_has_role('ada', 'pg_monitor', 'USAGE') AS monitors,
         has_schema_privilege('ada', 'shop', 'CREATE') AS creates FROM pg_roles WHERE rolname = 'ada'",
    ));
    app.key("secondary-enter");
    assert_eq!(app.copy_cell("rolcreatedb", 0), "true");
    assert_eq!(app.copy_cell("monitors", 0), "true");
    assert_eq!(app.copy_cell("creates", 0), "false");

    app.choose_in_menu(Role::TreeItem, &schema, "Permissions…");
    app.until_role(Role::ListItem, &user);
    app.type_text(&user);
    app.click_role(Role::CheckBox, "May give CREATE to others");
    app.screenshot("permissions");
    app.click("Apply");
    app.until_label(&format!("Permissions on {schema} changed"));
    app.click_role(Role::Tab, "console");
    app.key("secondary-enter");
    app.until("the right", |window| {
        window.find_all_by_role(Role::Cell).into_iter().find(|cell| cell.label() == Some("true"))
    });

    app.choose_in_menu(Role::TreeItem, &schema, "Permissions…");
    app.until_role(Role::ListItem, &user);
    app.type_text(&user);
    app.click("None");
    app.click("Apply");
    // The message of the first time is still there.
    app.until("the dialog to close", |window| window.find_all_by_label("Apply").is_empty().then_some(()));
    app.choose_in_menu(Role::TreeItem, "postgres", "Users and Roles…");
    app.click_role(Role::ListItem, &user);
    app.until_label("Rights");
    app.screenshot("users");
    app.click("Drop");
    app.click("Apply");
    app.until_label("Users and roles changed");
    app.choose_in_menu(Role::TreeItem, &schema, "Drop…");
    app.until_label(&format!("Drop Schema {schema}"));
    app.click("Drop");
    app.until("the schema to go", |window| window.find_all_by_label(&schema).is_empty().then_some(()));
}
