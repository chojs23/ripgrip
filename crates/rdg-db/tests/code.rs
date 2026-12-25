//! What the editor knows about SQL. None of this needs a server.

use rdg_db::{
    Catalog, ColumnInfo, Engine, ForeignKey, Schema, Table, TableKind,
    code::{extend, usages},
};

fn column(name: &str, type_name: &str) -> ColumnInfo {
    ColumnInfo { name: name.into(), type_name: type_name.into(), ..ColumnInfo::default() }
}

fn table(name: &str, columns: Vec<ColumnInfo>, foreign_keys: Vec<ForeignKey>) -> Table {
    Table { name: name.into(), kind: TableKind::Table, comment: None, columns, indexes: Vec::new(), foreign_keys }
}

/// Customers with orders.
fn shop() -> Catalog {
    let id = || ColumnInfo { primary_key: true, not_null: true, identity: true, ..column("id", "integer") };
    let key = ForeignKey {
        name: "orders_customer_id_fkey".into(),
        columns: vec!["customer_id".into()],
        target_schema: "public".into(),
        target_table: "customers".into(),
        target_columns: vec!["id".into()],
    };
    let customers = vec![id(), ColumnInfo { not_null: true, ..column("name", "text") }, column("city", "text")];
    let total = ColumnInfo { generated: true, ..column("total", "numeric") };
    let orders = vec![id(), column("customer_id", "integer"), column("placed", "date"), total];
    let tables = vec![table("customers", customers, Vec::new()), table("orders", orders, vec![key])];
    let public = Schema { name: "public".into(), tables, routines: Vec::new() };
    Catalog { schemas: vec![public], default_schema: Some("public".into()), ..Catalog::default() }
}

/// The text without `|`, which stands for the caret.
fn at_caret(text: &str) -> (String, usize) {
    (text.replace('|', ""), text.find('|').expect("caret marker"))
}

/// Puts `[` and `]` around every usage of the name at the caret.
fn marked(text: &str) -> String {
    let (mut text, offset) = at_caret(text);
    let found = usages(Some(&shop()), Engine::Postgres, &text, offset, true).expect("a name");
    for place in found.places.into_iter().rev() {
        text.insert(place.end, ']');
        text.insert(place.start, '[');
    }
    text
}

#[test]
fn finds_every_usage_of_a_name() {
    // An alias belongs to its own query, also if another one uses the same.
    assert_eq!(
        marked("select c|.name from customers c where exists (select 1 from orders c where c.id = 1) and c.city = 'x'"),
        "select [c].name from customers [c] where exists (select 1 from orders c where c.id = 1) and [c].city = 'x'"
    );
    // The name of a CTE ends with its statement.
    assert_eq!(
        marked(
            "with recent as (select id from orders) select * from rec|ent r join recent on true; select * from recent"
        ),
        "with [recent] as (select id from orders) select * from [recent] r join [recent] on true; select * from recent"
    );
    // A column is the same through subqueries, stars and other statements.
    assert_eq!(
        marked(
            "select s.customer_id from (select * from orders) s order by customer|_id; update orders set customer_id = 1"
        ),
        "select s.[customer_id] from (select * from orders) s order by [customer_id]; update orders set [customer_id] = 1"
    );
    // The name of a result column hides it from there on.
    assert_eq!(
        marked("select s.who from (select c.name as wh|o from customers c) s order by who"),
        "select s.[who] from (select c.name as [who] from customers c) s order by [who]"
    );
    assert_eq!(
        marked(
            "insert into customers (na|me, city) values ('a', 'b') on conflict (name) do update set city = excluded.city, name = excluded.name"
        ),
        "insert into customers ([name], city) values ('a', 'b') on conflict ([name]) do update set city = excluded.city, [name] = excluded.[name]"
    );
}

#[test]
fn extends_the_selection_step_by_step() {
    let (text, offset) = at_caret("select 1; select name from customers where city = low|er('X') and id > 3");
    let mut selection = offset..offset;
    let mut steps = Vec::new();
    while selection != (0..text.len()) {
        selection = extend(Engine::Postgres, &text, selection);
        steps.push(text[selection.clone()].to_owned());
    }
    let condition = "city = lower('X')";
    let clause = format!("{condition} and id > 3");
    let statement = format!("select name from customers where {clause}");
    assert_eq!(steps, ["lower", "lower('X')", condition, &clause, &format!("where {clause}"), &statement, &text]);
}
