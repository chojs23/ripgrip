//! What the editor knows about SQL. None of this needs a server.

use rdg_db::{
    Catalog, ColumnInfo, Engine, ForeignKey, Schema, Table, TableKind,
    code::{check, extend, usages},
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

/// The messages of all problems, each after the text that it is about.
fn problems(engine: Engine, text: &str) -> Vec<String> {
    let found = check(Some(&shop()), engine, text, false);
    found.into_iter().map(|problem| format!("{}: {}", &text[problem.range], problem.message)).collect()
}

/// The text after the first fix of its first problem.
fn fixed(engine: Engine, text: &str) -> String {
    let problem = check(Some(&shop()), engine, text, false).into_iter().next().expect("a problem");
    let mut text = text.to_owned();
    let mut edits = problem.fixes.into_iter().next().expect("a fix").edits;
    edits.sort_by_key(|edit| edit.range.start);
    for edit in edits.into_iter().rev() {
        text.replace_range(edit.range, &edit.text);
    }
    text
}

#[test]
fn finds_mistakes_with_names() {
    let problems = |text| problems(Engine::Postgres, text);
    assert_eq!(problems("select * from custmers"), ["custmers: There is no table or view custmers."]);
    assert_eq!(problems("select nme from customers"), ["nme: There is no column nme."]);
    assert_eq!(problems("select c.nme from customers c"), ["nme: customers has no column nme."]);
    assert_eq!(problems("select x.name from customers c"), ["x: Nothing in FROM is called x."]);
    assert_eq!(
        problems("select id from customers c join orders o on o.customer_id = c.id"),
        ["id: id could be from c or o."]
    );
    assert_eq!(
        problems("select name as who from customers where who = 'x'"),
        ["who: who is the name of a result column, which only GROUP BY, HAVING and ORDER BY can use."]
    );
    assert_eq!(problems("with a as (select 1) select name from customers"), ["a: Nothing uses a."]);
    assert_eq!(problems("select s.city from (select name from customers) s"), ["city: s has no column city."]);
}

#[test]
fn finds_mistakes_with_rows() {
    let problems = |text| problems(Engine::Postgres, text);
    assert_eq!(
        problems("insert into customers (name, city, name) values ('a', null)"),
        ["name: name is there twice.", "'a', null: 2 values for 3 columns."]
    );
    assert_eq!(
        problems("insert into orders (customer_id, total) select id, name, city from customers"),
        ["select: 3 values for 2 columns."]
    );
    assert_eq!(problems("update customers set name = null where id = 1"), ["null: name cannot be NULL."]);
    assert_eq!(problems("update orders set total = 5 where id = 1"), ["5: The database computes total itself."]);
    assert_eq!(
        problems("select city, name, count(*) from customers group by city"),
        ["name: This is neither in GROUP BY nor in a function such as max()."]
    );
    assert_eq!(
        problems("select city from customers where count(*) > 1 group by city"),
        ["count(*): WHERE picks rows before they are grouped. Put this condition into HAVING."]
    );
    assert_eq!(
        problems("select id from customers union select id, placed from orders"),
        ["select: This side has 2 columns, and the first one 1."]
    );
    assert_eq!(
        problems("select 1 from orders a join orders b on a.customer_id = a.customer_id"),
        ["a.customer_id = a.customer_id: This compares a value with itself."]
    );
}

#[test]
fn offers_to_fix_what_it_finds() {
    let postgres = |text| fixed(Engine::Postgres, text);
    assert_eq!(postgres("select * from custmoers"), "select * from customers");
    assert_eq!(
        postgres("select id from customers c join orders o on o.customer_id = c.id"),
        "select c.id from customers c join orders o on o.customer_id = c.id"
    );
    assert_eq!(
        postgres("select c.name from customers c join orders o"),
        "select c.name from customers c join orders o on o.customer_id = c.id"
    );
    assert_eq!(
        postgres("select city, name, count(*) from customers group by city order by 1"),
        "select city, name, count(*) from customers group by city, name order by 1"
    );
    assert_eq!(
        postgres("with a as (select 1), b as (select 2 x) select x from b"),
        "with b as (select 2 x) select x from b"
    );
    assert_eq!(postgres("select id from customers where city=null"), "select id from customers where city IS NULL");
    assert_eq!(fixed(Engine::Mysql, "select count (*) from orders"), "select count(*) from orders");
}

/// The editor asks after every letter, so nothing may depend on a finished statement.
#[test]
fn checks_a_statement_while_it_is_written() {
    let statements = [
        "WITH big AS (SELECT * FROM orders o WHERE o.total > 10) SELECT c.name, max(b.id) FROM customers c JOIN big b \
         ON b.customer_id = c.id AND b.placed = NULL WHERE c.city IN ('a', 'b') OR c.id BETWEEN 1 AND 5 GROUP BY 1",
        "SELECT * FROM customers JOIN orders USING (id) WHERE CASE WHEN city IS NULL THEN 1 ELSE NULL END = 1",
        "INSERT INTO customers (name, city) VALUES ('a', lower('b')), ('c', NULL) RETURNING id",
        "UPDATE orders o SET placed = c.name FROM customers c WHERE c.id = o.customer_id",
    ];
    for sql in statements {
        for engine in [Engine::Postgres, Engine::Mysql, Engine::Sqlite] {
            for end in 0..=sql.len() {
                check(Some(&shop()), engine, &sql[..end], false);
            }
        }
    }
}
