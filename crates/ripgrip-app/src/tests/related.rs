//! Rows go into a file together with those that they need.

use ripgrip_db::{
    ColumnInfo, Value,
    edit::{EditTarget, RowKey},
    related::ChosenRows,
};

use super::*;

const PAYMENTS: &str = "
    CREATE TABLE payments (id INTEGER PRIMARY KEY, order_id INTEGER REFERENCES orders(id), card TEXT);
    INSERT INTO payments (order_id, card) VALUES (1, '1234-5678'), (1, '1234-9999'), (2, '5555-0000');
";

#[test]
fn an_order_is_exported_with_its_customer_and_payments() {
    let mut app = Driver::open_files(&[("shop", &format!("{SHOP}{PAYMENTS}"))]);
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_cell("id", 0, "1");
    app.choose_in_cell("id", 0, "Export with Related Rows…");
    app.until_label("orders: 1");
    app.until_label("customers: 1");
    app.until_label("4 rows");
    app.click_role(Role::Button, "customers: 1");
    app.until_role(Role::CheckBox, "email");
    app.screenshot("related rows");
    app.click_role(Role::CheckBox, "payments");
    app.until_label("payments: 0");
    app.until_label("2 rows");
    app.click("Cancel");

    let path = app.folder.path().join("order.sql");
    let source = Store::new(app.folder.path()).load_sources().unwrap().remove(0);
    let id = ColumnInfo { name: "id".into(), primary_key: true, ..ColumnInfo::default() };
    let target = EditTarget { engine: source.engine, schema: "main".into(), table: "orders".into() };
    let keys = vec![RowKey::new([(&id, &Value::Number("1".into()))].into_iter())];
    let (rows, main) = (ChosenRows { target, keys }, app.main.clone());
    let dialog = app.act(|window, cx| main.update(cx, |main, cx| main.export_related(source.id, rows, window, cx)));
    let dialog = dialog.unwrap();
    app.until_label("4 rows");
    app.act(|window, cx| dialog.update(cx, |dialog, cx| dialog.write(path.clone(), window, cx)));
    app.until_label("4 rows written to order.sql");
    let script = std::fs::read_to_string(path).unwrap();
    assert!(script.contains("INSERT INTO payments") && !script.contains("ben@example.com"), "{script}");
}
