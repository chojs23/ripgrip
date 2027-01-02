//! What the editor knows about SQL. None of this needs a server.

use std::ops::Range;

use ripgrip_db::{
    Catalog, ColumnInfo, Completing, DbObject, Engine, ForeignKey, Index, ObjectKind, Qualify, Routine, RoutineKind,
    Schema, Table, TableKind,
    code::{
        Check, Form, UsageSearch, call_at, changes, check, describe, extend, fix_all, hints, merge, surround, usages,
    },
    complete::{Clause, Template, Wishes, complete, complete_clause},
    template::{Statement, statement},
};

fn column(name: &str, type_name: &str) -> ColumnInfo {
    ColumnInfo { name: name.into(), type_name: type_name.into(), ..ColumnInfo::default() }
}

fn table(name: &str, columns: Vec<ColumnInfo>, foreign_keys: Vec<ForeignKey>) -> Table {
    Table { columns, foreign_keys, ..Table::new(name, TableKind::Table) }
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
        ..ForeignKey::default()
    };
    let customers = vec![id(), ColumnInfo { not_null: true, ..column("name", "text") }, column("city", "text")];
    let total = ColumnInfo { generated: true, ..column("total", "numeric") };
    let orders = vec![id(), column("customer_id", "integer"), column("placed", "date"), total];
    let tables = vec![table("customers", customers, Vec::new()), table("orders", orders, vec![key])];
    let public = Schema { name: "public".into(), tables, ..Schema::default() };
    Catalog { schemas: vec![public], default_schema: Some("public".into()), ..Catalog::default() }
}

/// The text without its first `|`, which stands for the caret.
fn at_caret(text: &str) -> (String, usize) {
    (text.replacen('|', "", 1), text.find('|').expect("caret marker"))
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
    // Two names can differ in nothing but their letter case, and one without quotes is a small one.
    assert_eq!(
        marked("select C.id, c|.name, \"C\".id from customers c join orders \"C\" on true"),
        "select [C].id, [c].name, \"C\".id from customers [c] join orders \"C\" on true"
    );
    assert_eq!(
        marked("select s.day| from (values (1, 2)) s(day, n)"),
        "select s.[day] from (values (1, 2)) s([day], n)"
    );
    assert_eq!(
        marked("with recursive t(n) as (values (1) union all select n| + 1 from t where n < 3) select t.n from t"),
        "with recursive t([n]) as (values (1) union all select [n] + 1 from t where [n] < 3) select t.[n] from t"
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
fn finds_commands_that_do_not_exist() {
    assert_eq!(problems(Engine::Postgres, "select 1; selcet 2; listen a"), ["selcet: There is no command selcet."]);
    assert_eq!(fixed(Engine::Postgres, "selcet 2"), "select 2");
    assert_eq!(problems(Engine::MongoDb, "shwo dbs"), ["shwo: There is no command shwo."]);
}

#[test]
fn knows_names_that_are_words_of_sql() {
    let sql = "with view as (select id as event from orders) select temp.id, full.event from (select id from orders) temp \
               join view full on full.event = temp.id";
    assert_eq!(problems(Engine::Mysql, sql), [""; 0]);
    assert_eq!(
        marked("select te|mp.id from customers temp where temp.name = 'x'"),
        "select [temp].id from customers [temp] where [temp].name = 'x'"
    );
}

#[test]
fn sorts_a_union_by_the_names_of_its_result() {
    let sql =
        "select name as who from customers union (select placed from orders order by placed limit 1) order by who";
    assert_eq!(problems(Engine::Postgres, sql), [""; 0]);
    assert_eq!(
        marked("(select id as nu|mber from customers) union all (select id from orders) order by number"),
        "(select id as [number] from customers) union all (select id from orders) order by [number]"
    );
}

#[test]
fn knows_the_ways_of_sql_server_to_read_and_write_tables() {
    let problems = |text| problems(Engine::SqlServer, text);
    let applied = "select c.name, o.total from customers c outer apply (select top 1 total from orders) o";
    let turned = "select p.id, p.a from (select id, city, name from customers) s pivot (max(city) for name in (a)) p";
    let counted = "with n(i) as (select 1 union all select i + 1 from n where i < 9) select i from n";
    for sql in [
        applied,
        turned,
        counted,
        "delete top (1) customers where city = 'x'",
        "delete c from customers c where c.id = 1",
    ] {
        assert_eq!(problems(sql), [""; 0]);
    }
    assert_eq!(problems("update top (1) customers set nme = 'x'"), ["nme: customers has no column nme."]);
}

#[test]
fn knows_words_that_are_no_columns() {
    for (engine, sql) in [
        (Engine::Postgres, "select id between symmetric 7 and 3, name is not nfc normalized from customers"),
        (Engine::Postgres, "select u.a, u.b from unnest(array[1], array['x']) u (a, b)"),
        (Engine::SqlServer, "select datediff(ms, placed, placed), round(total, 1, 1), next value for n from orders"),
        (Engine::Mysql, "select distinctrow timestampdiff(minute, placed, placed) from orders"),
    ] {
        assert_eq!(problems(engine, sql), [""; 0]);
    }
}

#[test]
fn knows_the_row_that_an_insert_wants_to_add() {
    let problems = |text| problems(Engine::Mysql, text);
    let named =
        "insert into customers (id, name) values (1, 'a') as new (i, n) on duplicate key update name = new.n, city = i";
    assert_eq!(problems(named), [""; 0]);
    let wrong = "insert into customers (id, nme) values (1, 'a') as new on duplicate key update name = new.name";
    assert_eq!(problems(wrong), ["nme: customers has no column nme."]);
    let read = "insert into customers (id) select o.id from orders o on duplicate key update city = o.placed";
    assert_eq!(problems(read), [""; 0]);
    assert_eq!(
        marked(
            "insert into customers as c| (name) values ('a') on conflict (name) do update set city = excluded.city || c.city"
        ),
        "insert into customers as [c] (name) values ('a') on conflict (name) do update set city = excluded.city || [c].city"
    );
}

#[test]
fn knows_the_columns_that_a_recursive_query_adds() {
    let sql = "with recursive t (n) as (select 1 union all select n + 1 from t) search depth first by n set place \
               select n, place, nme from t";
    assert_eq!(problems(Engine::Postgres, sql), ["nme: There is no column nme."]);
    // It is read after each key.
    (0..sql.len()).for_each(|end| drop(problems(Engine::Postgres, &sql[..end])));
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

/// Like the shop, with a table for every type and with routines.
fn stock() -> Catalog {
    let mut catalog = shop();
    let index = |name: &str, column: &str| Index {
        name: name.into(),
        unique: false,
        constraint: false,
        partial: false,
        columns: vec![column.into()],
        ..Index::default()
    };
    let columns = vec![column("code", "varchar(5)"), column("price", "numeric"), column("made", "date")];
    let indexes = vec![index("stock_made", "made")];
    let schema = &mut catalog.schemas[0];
    schema.tables.push(Table { indexes, ..table("stock", columns, Vec::new()) });
    let routine = |name: &str, arguments: &str, kind| Routine {
        name: name.into(),
        arguments: arguments.into(),
        kind,
        is_table: false,
    };
    schema.routines = vec![
        routine("tax", "price numeric, rate numeric", RoutineKind::Function),
        routine("restock", "code text", RoutineKind::Procedure),
    ];
    catalog
}

/// The arguments around `|`, with the current one in `<` and `>`.
fn arguments(engine: Engine, marked: &str) -> Vec<String> {
    let offset = marked.find('|').expect("a caret");
    let mut catalog = stock();
    let rounded = Routine {
        arguments: "price numeric, VARIADIC rates numeric[]".into(),
        ..catalog.schemas[0].routines[0].clone()
    };
    catalog.schemas[0].routines.push(rounded);
    if engine == Engine::SqlServer {
        catalog.schemas[0].routines[1].arguments = "@code varchar(5), @left decimal(10,2) OUT".into();
    }
    let call = call_at(Some(&catalog), engine, &marked.replacen('|', "", 1), offset);
    let form = |form: Form| match form.current {
        Some(Range { start, end }) => {
            format!("{}<{}>{}", &form.text[..start], &form.text[start..end], &form.text[end..])
        }
        None => form.text,
    };
    call.into_iter().flat_map(|call| call.forms).map(form).collect()
}

#[test]
fn shows_the_arguments_of_a_call() {
    let postgres = |marked| arguments(Engine::Postgres, marked);
    let first = ["tax(<price numeric>, rate numeric)", "tax(<price numeric>, VARIADIC rates numeric[])"];
    let second = ["tax(price numeric, <rate numeric>)", "tax(price numeric, <VARIADIC rates numeric[]>)"];
    assert_eq!(postgres("select tax(|"), first);
    assert_eq!(postgres("select tax(coalesce(price, 1)|, 2) from stock"), first);
    assert_eq!(postgres("select public.tax(coalesce(price, 1), (2 + |) from stock"), second);
    assert_eq!(postgres("select tax(rate => |, price => 1)")[0], second[0]);
    let third = ["tax(price numeric, rate numeric)", "tax(price numeric, <VARIADIC rates numeric[]>)"];
    assert_eq!(postgres("select tax(1, 2, |)"), third);
    assert_eq!(postgres("select tax(1, 2)|"), [""; 0]);
    assert_eq!(postgres("call restock(|)"), ["restock(<code text>)"]);
    assert_eq!(postgres("select * from stock where code in (lower(|"), ["lower(<text>)"]);

    assert_eq!(postgres("select lag(price, |"), ["lag(expression [, <rows> [, default]])"]);
    assert_eq!(postgres("select coalesce(1, 2, 3, |"), ["coalesce(value, value, <…>)"]);
    assert_eq!(postgres("select extract(day from |"), ["extract(field FROM <timestamp>)"]);
    assert_eq!(postgres("select substring(code from 2 for |"), ["substring(text, start [, <length>])"]);
    assert_eq!(postgres("select count(|"), ["count(<*>)", "count(<[DISTINCT] expression>)"]);

    let mssql = |marked| arguments(Engine::SqlServer, marked);
    let left = ["restock(@code varchar(5), <@left decimal(10,2) OUT>)"];
    assert_eq!(mssql("exec restock |"), ["restock(<@code varchar(5)>, @left decimal(10,2) OUT)"]);
    assert_eq!(mssql("exec public.restock 'a', |"), left);
    assert_eq!(mssql("exec @done = restock @left = | "), left);
}

/// The script with `<` and `>` around every use of something in the schema `public`.
fn used(engine: Engine, name: &str, script: &str) -> String {
    let (name, column) = name.split_once('.').map_or((name, None), |(name, column)| (name, Some(column.to_owned())));
    let (kind, is_table) = match name {
        "tax" | "restock" => (ObjectKind::Routine { kind: RoutineKind::Function, arguments: String::new() }, false),
        _ => (ObjectKind::Table(TableKind::Table), true),
    };
    assert!(is_table || column.is_none());
    let object = DbObject { schema: "public".into(), name: name.into(), kind };
    let mut marked = script.to_owned();
    for place in UsageSearch::new(engine, object, column).places(Some(&stock()), script).into_iter().rev() {
        marked.insert(place.end, '>');
        marked.insert(place.start, '<');
    }
    marked
}

#[test]
fn finds_what_scripts_use() {
    let postgres = |name, script| used(Engine::Postgres, name, script);
    let script = "select orders.id, 'orders' from orders; -- orders
        with orders as (select 1) select * from orders;
        select * from archive.orders; delete from public.\"orders\" where id in (select 1 as orders);
        create index orders_id on orders using btree (id); grant select on customers, orders to app;
        create function f() returns int as $$ declare o orders%rowtype; begin
          select count(*) from orders; return 1; end $$ language plpgsql";
    let marked = "select <orders>.id, 'orders' from <orders>; -- orders
        with orders as (select 1) select * from orders;
        select * from archive.orders; delete from public.<\"orders\"> where id in (select 1 as orders);
        create index orders_id on <orders> using btree (id); grant select on customers, <orders> to app;
        create function f() returns int as $$ declare o <orders>%rowtype; begin
          select count(*) from <orders>; return 1; end $$ language plpgsql";
    assert_eq!(postgres("orders", script), marked);

    let script = "select o.id, c.id from orders o join customers c on c.id = customer_id;
        create table items (id int, order_id int references orders (id), city int references customers (id));
        alter table customers rename id to number; comment on column customers.id is 'id';";
    let marked = "select o.id, c.<id> from orders o join customers c on c.<id> = customer_id;
        create table items (id int, order_id int references orders (id), city int references customers (<id>));
        alter table customers rename <id> to number; comment on column customers.<id> is 'id';";
    assert_eq!(postgres("customers.id", script), marked);

    let script = "select tax(1, 2), archive.tax(1), tax from stock tax; drop function if exists public.tax;
        do $$ begin perform tax(1, 2); end $$";
    let marked = "select <tax>(1, 2), archive.tax(1), tax from stock tax; drop function if exists public.<tax>;
        do $$ begin perform <tax>(1, 2); end $$";
    assert_eq!(postgres("tax", script), marked);
    let mssql = used(Engine::SqlServer, "restock", "exec @done = restock 'restock'\nexecute public.restock 'a'");
    assert_eq!(mssql, "exec @done = <restock> 'restock'\nexecute public.<restock> 'a'");
}

#[test]
fn knows_the_words_of_redshift() {
    let problems = |text| problems(Engine::Redshift, text);
    let queries = [
        "SELECT TOP 10 c.name, getdate() FROM customers c",
        "SELECT name FROM customers QUALIFY row_number() OVER (PARTITION BY city ORDER BY id) = 1",
        "SELECT name FROM customers MINUS SELECT city FROM customers",
        "SELECT id * 2 AS twice, twice + 1 AS more FROM customers",
        r"UNLOAD ('SELECT * FROM customers WHERE city = \'Oslo\'') TO 's3://bucket/customers_' PARQUET; SELECT 1",
        "CREATE TABLE sums DISTSTYLE KEY DISTKEY (city) SORTKEY (city) AS SELECT city, count(*) AS n FROM customers GROUP BY city",
        "SELECT datediff(day, min(c.id), max(c.id)), listagg(c.name, ', ') WITHIN GROUP (ORDER BY c.name) FROM customers c",
    ];
    for query in queries {
        assert_eq!(problems(query), [] as [&str; 0], "{query}");
    }
    assert_eq!(problems("SELECT nme FROM customers QUALIFY 1 = 1"), ["nme: There is no column nme."]);
}

fn problems_of_stock(engine: Engine, text: &str) -> Vec<String> {
    let found = check(Some(&stock()), engine, text, false);
    found.into_iter().map(|problem| format!("{}: {}", &text[problem.range], problem.message)).collect()
}

#[test]
fn finds_mistakes_in_a_routine() {
    let function = |variables: &str, steps: &str| {
        let text = format!(
            "CREATE FUNCTION f(p_id int) RETURNS int LANGUAGE plpgsql AS $$ DECLARE {variables} BEGIN {steps} END $$;"
        );
        problems(Engine::Postgres, &text)
    };
    assert_eq!(
        function("n int;", "SELECT nme INTO n FROM customers WHERE id = p_id; nn := 1; RETURN n;"),
        ["nme: There is no column or variable nme.", "nn: There is no variable nn."]
    );
    assert_eq!(
        function("city text;", "SELECT name INTO city FROM customers WHERE city = 'Oslo' AND id = p_id; RETURN 1;"),
        ["city: city is a column and a variable here, and PostgreSQL refuses that."]
    );
    assert_eq!(
        function("n int;", "IF p_id = 1 THEN RETURN 1; END IF;"),
        ["n: Nothing uses n.", "END: The function can get here without a RETURN, and then it fails."]
    );
    assert_eq!(
        function("", "RAISE NOTICE '% of %', p_id; RETURN 1; p_id := 2;"),
        ["'% of %', p_id: Places for values in the text: 2. Values: 1.", "p_id := 2: This never runs."]
    );
    assert_eq!(
        problems(
            Engine::Mysql,
            "CREATE TRIGGER t BEFORE INSERT ON customers FOR EACH ROW BEGIN SELECT 1; SET NEW.town = 'Oslo'; END"
        ),
        [
            "SELECT: Only a procedure can return the rows of a query. INTO keeps them in variables.",
            "town: customers has no column town."
        ]
    );
    assert_eq!(
        fixed(Engine::Mysql, "CREATE PROCEDURE p(id INT) BEGIN DELETE FROM customers WHERE id = id; END"),
        "CREATE PROCEDURE p(id INT) BEGIN DELETE FROM customers WHERE customers.id = id; END"
    );
}

#[test]
fn finds_values_that_cannot_be() {
    let postgres = |text| problems_of_stock(Engine::Postgres, text);
    assert_eq!(
        postgres(
            "insert into stock (code, price, made) values ('abcdef', 'cheap', '2024-02-30'), ('abc', '5', 'today')"
        ),
        [
            "'abcdef': code holds at most 5 characters, and this has 6.",
            "'cheap': price holds numbers, and this is none.",
            "'2024-02-30': There is no such date or time.",
        ]
    );
    assert_eq!(
        postgres("select 1 from stock s where s.price in (1, 'x') and made between '2024-13-01' and '2025-01-01'"),
        ["'x': price holds numbers, and this is none.", "'2024-13-01': There is no such date or time."]
    );
    assert_eq!(postgres("select date '2023-02-29'"), ["'2023-02-29': There is no such date or time."]);
}

#[test]
fn finds_mistakes_with_calls() {
    let postgres = |text| problems_of_stock(Engine::Postgres, text);
    assert_eq!(postgres("select nullif(price) from stock"), ["nullif(price): nullif takes 2 arguments, not 1."]);
    assert_eq!(
        postgres(
            "select round(max(price), 1, 2), substring('ab' from 1 for 2), rank(5) within group (order by price) from stock"
        ),
        ["round(max(price), 1, 2): round takes 1 to 2 arguments, not 3."]
    );
    assert_eq!(postgres("insert into stock (code) values (array_to_string(array['a', 'b'], ','))"), [""; 0]);
    assert_eq!(postgres("select tax(1, 2, 3)"), ["tax(1, 2, 3): tax takes at most 2 arguments, not 3."]);
    assert_eq!(postgres("select restock('a')"), ["restock: restock is a procedure, so it needs CALL."]);
}

#[test]
fn finds_parts_that_do_nothing() {
    let hints = |text: &str| {
        let found = check(Some(&shop()), Engine::Postgres, text, false);
        assert!(found.iter().all(|problem| problem.is_hint), "{found:?}");
        let mut found: Vec<&str> = found.into_iter().map(|problem| &text[problem.range]).collect();
        found.dedup();
        found.join(" | ")
    };
    assert_eq!(
        hints("select c.name as name, id as Id from customers as c order by id asc, name desc"),
        "as name | asc"
    );
    assert_eq!(hints("select coalesce(city, null, name), coalesce(city, '-', name) from customers"), "null | name");
    assert_eq!(hints("select 1 from customers c where exists (select 1 from orders limit 1) limit 1"), "limit 1");
    assert_eq!(
        hints("select s.id from (select id, name, city from customers order by city) s join orders o on o.id = s.id"),
        "name | city"
    );
    assert_eq!(hints("with a as (select id, name from customers) select * from a"), "");
    assert_eq!(
        fixed(Engine::Postgres, "select coalesce(id + 1, null) * 2, coalesce(id + 1, null) from customers"),
        "select (id + 1) * 2, coalesce(id + 1, null) from customers"
    );
    // Without these columns, the subqueries would give other rows.
    for column in ["unnest(array[1, 2]) as n", "count(*) as n"] {
        assert_eq!(hints(&format!("select s.one from (select 1 as one, {column} from customers) s")), "");
    }
}

#[test]
fn finds_mistakes_with_result_columns() {
    let mysql = |text| problems_of_stock(Engine::Mysql, text);
    assert_eq!(
        mysql("select * from (select * from customers c join orders o on o.customer_id = c.id) t"),
        ["*: id is there twice."]
    );
    assert_eq!(
        fixed(
            Engine::Postgres,
            "create view v as select c.id, o.id from customers c join orders o on o.customer_id = c.id"
        ),
        "create view v as select c.id, o.id as o_id from customers c join orders o on o.customer_id = c.id"
    );
    assert_eq!(
        problems(Engine::Postgres, "create view v as select id + 1 from customers"),
        ["id + 1: This column gets a name that the server makes up. Give it one with AS."]
    );
    assert_eq!(
        fixed(Engine::Postgres, "select lower(city) as city, count(*) from customers group by city"),
        "select lower(city) as city, count(*) from customers group by lower(city)"
    );
}

#[test]
fn finds_mistakes_when_a_table_changes() {
    let postgres = |text| problems_of_stock(Engine::Postgres, text);
    assert_eq!(
        postgres("alter table stock add column a int not null, add b int not null default 0, drop column made"),
        [
            "not null: The rows of the table get no value for this column, so it needs a DEFAULT.",
            "made: This also changes the index stock_made.",
        ]
    );
    assert_eq!(
        problems_of_stock(Engine::Sqlite, "alter table stock drop column made"),
        ["made: SQLite cannot drop this column, as the index stock_made uses it."]
    );
    assert_eq!(
        fixed(Engine::Mysql, "create table t (id int auto_increment, name text)"),
        "create table t (id int auto_increment PRIMARY KEY, name text)"
    );
}

#[test]
fn fixes_all_problems_of_a_kind_at_once() {
    let text = "select 1 from customers where city = null;\nselect 1 from orders where placed <> null and id = null";
    let found = check(Some(&shop()), Engine::Postgres, text, false);
    let change = fix_all(&found, Check::NullComparison).expect("more than one");
    assert_eq!(change.title, "Fix all 3 of this kind");
    let (edit, _) = merge(text, change.edits, &[]).expect("a change");
    assert_eq!(
        format!("{}{}{}", &text[..edit.range.start], edit.text, &text[edit.range.end..]),
        "select 1 from customers where city IS NULL;\nselect 1 from orders where placed IS NOT NULL and id IS NULL"
    );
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

/// The text with something around what is between `[` and `]`, and `|` where the user goes on.
fn surrounded(text: &str, title: &str, own: &[Template]) -> String {
    let range = text.find('[').expect("a start")..text.find(']').expect("an end") - 1;
    let text = text.replace(['[', ']'], "");
    let found = surround(Engine::Postgres, &text, range, own);
    let titles: Vec<String> = found.iter().map(|change| change.title.clone()).collect();
    let change = found.into_iter().find(|change| change.title == title);
    let change = change.unwrap_or_else(|| panic!("{title} is not one of {titles:?}"));
    let edit = &change.edits[0];
    let mut text = format!("{}{}{}", &text[..edit.range.start], edit.text, &text[edit.range.end..]);
    text.insert(change.stops[0].start, '|');
    text
}

#[test]
fn surrounds_a_part_of_a_statement() {
    let own = [Template { name: "json".into(), text: "to_jsonb(${selected})->${key}".into() }];
    assert_eq!(surrounded("SELECT a[] + 1", "(…)", &own), "SELECT (a)| + 1");
    assert_eq!(surrounded("select [a + 1 ]from t", "coalesce(…, 0)", &own), "select coalesce(a + 1, |0) from t");
    assert_eq!(surrounded("SELECT [it's]", "'…'", &own), "SELECT 'it''s'|");
    assert_eq!(surrounded("SELECT [a]", "json", &own), "SELECT to_jsonb(a)->|key");
    let transaction = "BEGIN; …; COMMIT;";
    assert_eq!(
        surrounded("[DELETE FROM a;\nDELETE FROM b;]\n", transaction, &own),
        "BEGIN;\nDELETE FROM a;\nDELETE FROM b;\nCOMMIT;|\n"
    );
    assert_eq!(surrounded("[SELECT 1];", "CREATE VIEW name AS …", &own), "CREATE VIEW |name AS\nSELECT 1;");
    // The comment ends with its line.
    assert_eq!(
        surrounded("[SELECT 1 -- one]", "SELECT * FROM (…) AS found", &own),
        "SELECT * FROM (SELECT 1 -- one\n) AS |found"
    );
    let words = surround(Engine::Mysql, r"SELECT 'a\b'", 7..12, &[]);
    let texts: Vec<_> = words.iter().map(|change| change.edits[0].text.as_str()).collect();
    assert_eq!(texts[3], r"CAST('a\b' AS char)");
    assert_eq!(texts[6], r"'''a\\b'''");
}

/// The text after the change with this title at the caret.
fn changed(engine: Engine, text: &str, title: &str) -> String {
    let (text, offset) = at_caret(text);
    let found = changes(Some(&shop()), engine, &text, offset..offset);
    let titles: Vec<String> = found.iter().map(|change| change.title.clone()).collect();
    let change = found.into_iter().find(|change| change.title == title);
    let edits = change.unwrap_or_else(|| panic!("{title} is not one of {titles:?}")).edits;
    let (edit, _) = merge(&text, edits, &[]).expect("a change");
    format!("{}{}{}", &text[..edit.range.start], edit.text, &text[edit.range.end..])
}

fn rewritten(text: &str, title: &str) -> String {
    changed(Engine::Postgres, text, title)
}

#[test]
fn writes_names_in_another_way() {
    assert_eq!(
        rewritten("select *| from customers", "Replace * with all columns"),
        "select id, name, city from customers"
    );
    assert_eq!(
        rewritten("select 고|객이름.city from customers 고객이름", "Replace the alias 고객이름 with customers"),
        "select customers.city from customers"
    );
    assert_eq!(
        rewritten("select o.*| from customers c join orders o on true", "Replace * with all columns"),
        "select o.id, o.customer_id, o.placed, o.total from customers c join orders o on true"
    );
    assert_eq!(
        rewritten("select customers.name from custom|ers where customers.id = 1", "Add the alias c"),
        "select c.name from customers c where c.id = 1"
    );
    assert_eq!(
        rewritten("select c|.name from customers as c where c.id = 1", "Replace the alias c with customers"),
        "select customers.name from customers where customers.id = 1"
    );
    assert_eq!(
        rewritten(
            "select na|me, placed from customers join orders o on customer_id = customers.id",
            "Name the table of every column"
        ),
        "select customers.name, o.placed from customers join orders o on o.customer_id = customers.id"
    );
    // Both have an `id`.
    assert_eq!(
        rewritten(
            "select c.na|me, o.placed from customers c join orders o on o.customer_id = c.id",
            "Remove the table in front of every column"
        ),
        "select name, placed from customers c join orders o on customer_id = c.id"
    );
    assert_eq!(
        rewritten("select name from customers natural| join orders", "Replace NATURAL with USING"),
        "select name from customers join orders using (id)"
    );
    assert_eq!(
        rewritten("select|*from customers", "Replace * with all columns"),
        "select id, name, city from customers"
    );
    // `c` belongs to the query in it, which has to see the outer one as well.
    assert_eq!(
        rewritten(
            "select 1 from custom|ers where exists (select 1 from customers c where c.id > customers.id)",
            "Add the alias c2"
        ),
        "select 1 from customers c2 where exists (select 1 from customers c where c.id > c2.id)"
    );
    // It is the one of the row that is there, which can be missing on the left.
    assert_eq!(
        rewritten("select *| from customers full join orders using (id)", "Replace * with all columns"),
        "select id, customers.name, customers.city, orders.customer_id, orders.placed, orders.total \
         from customers full join orders using (id)"
    );
    assert_eq!(
        rewritten(
            "select c|.city from customers c order by c.city collate \"C\"",
            "Replace the alias c with customers"
        ),
        "select customers.city from customers order by customers.city collate \"C\""
    );
}

#[test]
fn moves_queries_in_and_out_of_with() {
    let inline = "SELECT s.n FROM (SELECT count(*) AS n FROM orders) AS s WHERE s.n > 1";
    let with = "WITH s AS (SELECT count(*) AS n FROM orders)\nSELECT s.n FROM s WHERE s.n > 1";
    assert_eq!(rewritten(&inline.replace("orders)", "ord|ers)"), "Move the subquery to WITH s"), with);
    assert_eq!(rewritten(&with.replace("WITH s", "WITH s|"), "Put s where it is used"), inline);
    assert_eq!(
        rewritten("|select id from orders", "Wrap it in SELECT * FROM (…)"),
        "select * from (select id from orders) as t"
    );
    // What belongs to the view stays outside.
    assert_eq!(
        rewritten("create view v as |select id from orders with check option", "Wrap it in SELECT * FROM (…)"),
        "create view v as select * from (select id from orders) as t with check option"
    );
    assert_eq!(
        rewritten(
            "with a as (select 1) select * from (with a as (select 2) select * from a) x|",
            "Move the subquery to WITH x"
        ),
        "with a as (select 1), x as (with a as (select 2) select * from a) select * from x"
    );
}

#[test]
fn writes_conditions_in_another_way() {
    let list = "select 1 from customers c where id > 3 and c.city IN ('a', 'b')";
    let either = "select 1 from customers c where id > 3 and (c.city = 'a' or c.city = 'b')";
    assert_eq!(rewritten(&list.replace("IN", "IN|"), "Replace IN with OR"), either);
    assert_eq!(rewritten(&either.replace("'b'", "'b|'"), "Replace OR with IN"), list.replace("IN", "in"));

    let between = "select 1 from orders where total between 1 and 5 or id = 2";
    let two = "select 1 from orders where total >= 1 and total <= 5 or id = 2";
    assert_eq!(rewritten(&between.replace("total", "total|"), "Replace BETWEEN with two comparisons"), two);
    assert_eq!(rewritten(&two.replace("1 and", "1| and"), "Replace the two comparisons with BETWEEN"), between);

    assert_eq!(
        rewritten("select 1 from orders where total |<= abs(5) and id = 1", "Change to abs(5) >= total"),
        "select 1 from orders where abs(5) >= total and id = 1"
    );
    let on = "select c.id from customers c join orders o on c.id = o.id where o.total > 1";
    let using = "select c.id from customers c join orders o using (id) where o.total > 1";
    assert_eq!(rewritten(&on.replace(" on", " on|"), "Replace ON with USING"), using);
    assert_eq!(rewritten(&using.replace("using", "using|"), "Replace USING with ON"), on);
    assert_eq!(
        rewritten(
            "select case| when city is null then '-' else city end from customers",
            "Change to coalesce(city, '-')"
        ),
        "select coalesce(city, '-') from customers"
    );
    // `AND` and `NOT` take only what is next to them.
    assert_eq!(
        rewritten("select 1 from orders where id = 1 or id |= 2 or id = 3 and total > 1", "Replace OR with IN"),
        "select 1 from orders where id in (1, 2) or id = 3 and total > 1"
    );
    assert_eq!(
        rewritten("select 1 from orders where not total| between 1 and 5", "Replace BETWEEN with two comparisons"),
        "select 1 from orders where not (total >= 1 and total <= 5)"
    );
}

#[test]
fn a_new_statement_asks_for_each_value_on_its_own() {
    let key = |name| ColumnInfo { primary_key: true, ..column(name, "integer") };
    let table = table("places", vec![key("1"), key("new_p1")], Vec::new());
    assert_eq!(
        statement(Engine::Postgres, None, "public", &table, Statement::Update).unwrap(),
        "UPDATE public.places\nSET \"1\" = :new_p1_, new_p1 = :new_new_p1\nWHERE \"1\" = :p1 AND new_p1 = :new_p1;\n"
    );
}

#[test]
fn writes_results_and_rows_in_another_way() {
    let distinct = "select distinct city, name from customers where id > 1 order by city";
    let grouped = "select city, name from customers where id > 1 group by city, name order by city";
    assert_eq!(rewritten(&distinct.replace("distinct", "distinct|"), "Replace DISTINCT with GROUP BY"), grouped);
    assert_eq!(rewritten(&grouped.replace("group", "group|"), "Replace GROUP BY with DISTINCT"), distinct);
    assert_eq!(
        rewritten("select id, city as town from customers order by town| desc", "Replace town with 2"),
        "select id, city as town from customers order by 2 desc"
    );
    // `ORDER BY` looks for a name in the result first, and `GROUP BY` in the tables.
    assert_eq!(
        rewritten("select name as raw, city as name from customers order by name|", "Replace name with 2"),
        "select name as raw, city as name from customers order by 2"
    );
    // Names in quotes can differ in nothing but their letter case.
    assert_eq!(
        rewritten("select \"A\" as foo, b as \"a\" from t order by \"A\"|", "Replace \"A\" with 1"),
        "select \"A\" as foo, b as \"a\" from t order by 1"
    );
    // A column can also have the name `1`.
    assert_eq!(
        rewritten("select a + \"1\", a + 1 from t order by a + 1|", "Replace a + 1 with 2"),
        "select a + \"1\", a + 1 from t order by 2"
    );
    assert_eq!(
        rewritten("select lower(city) as city from customers group by 1|", "Replace 1 with lower(city)"),
        "select lower(city) as city from customers group by lower(city)"
    );
    let joined = "insert into customers (name, city) values ('a', 'b'),\n('c', 'd')";
    let apart =
        "insert into customers (name, city) values ('a', 'b');\ninsert into customers (name, city) values ('c', 'd')";
    assert_eq!(rewritten(&joined.replace("into", "into|"), "Split into 2 INSERTs"), apart);
    assert_eq!(rewritten(&apart.replacen("into", "into|", 1), "Join with the next INSERT"), joined);
    for other in [";\n-- note\ninsert", ";\ninsert into \"Customers\" (name, city) values ('e', 'f');\ninsert"] {
        let apart = apart.replace(";\ninsert", other);
        let found = changes(Some(&shop()), Engine::Postgres, &apart, 11..11);
        assert!(!found.iter().any(|change| change.title.starts_with("Join with")), "{apart}");
    }
    assert_eq!(
        rewritten(&joined.replace("name,", "name|,"), "Remove name and its values"),
        "insert into customers (city) values ('b'),\n('d')"
    );
    let update = "update orders o set placed = null from customers c where c.id = o.customer_id";
    assert_eq!(
        rewritten(&update.replace("set", "set|"), "Write a SELECT for its rows"),
        format!("SELECT o.* FROM orders o, customers c where c.id = o.customer_id;\n{update}")
    );
    let limited = "DELETE TOP (5) FROM orders WHERE id > 1";
    assert_eq!(
        changed(Engine::SqlServer, &limited.replace("DELETE", "DELETE|"), "Write a SELECT for its rows"),
        format!("SELECT TOP (5) orders.* FROM orders WHERE id > 1;\n{limited}")
    );
    let joined = "update orders o join (select 1 as id) c on c.id = o.id set o.placed = null";
    assert_eq!(
        changed(Engine::Mysql, &joined.replace("set", "set|"), "Write a SELECT for its rows"),
        format!("SELECT o.* FROM orders o join (select 1 as id) c on c.id = o.id;\n{joined}")
    );
    // These two only have a meaning of their own in other engines.
    for (engine, table) in [(Engine::Postgres, "ignore"), (Engine::Mysql, "only")] {
        let update = format!("update {table} set a = 1 where id = 1");
        assert_eq!(
            changed(engine, &update.replace("set", "set|"), "Write a SELECT for its rows"),
            format!("SELECT {table}.* FROM {table} where id = 1;\n{update}")
        );
    }
}

#[test]
fn writes_values_in_another_way() {
    let call = "select coalesce(city, name, 'none') from customers";
    let case =
        "select case when city is not null then city when name is not null then name else 'none' end from customers";
    assert_eq!(rewritten(&call.replace("coal", "coal|"), "Replace coalesce with CASE"), case);
    assert_eq!(rewritten(&case.replace("else", "else|"), "Change to coalesce(city, name, 'none')"), call);
    assert_eq!(
        rewritten("select case| when city = '' then null else city end from customers", "Change to nullif(city, '')"),
        "select nullif(city, '') from customers"
    );
    assert_eq!(
        changed(Engine::Mysql, "select if|(id > 1 or id < 0, 'a', 'b') from customers", "Replace if with CASE"),
        "select case when id > 1 or id < 0 then 'a' else 'b' end from customers"
    );
    let cast = "select cast(placed + 1 as timestamp(3) with time zone) from orders";
    let short = "select (placed + 1)::timestamp(3) with time zone from orders";
    assert_eq!(rewritten(&cast.replace("cast", "cast|"), "Change to (placed + 1)::timestamp(3) with time zone"), short);
    assert_eq!(
        rewritten("select o.placed::|text || 'x' from orders o", "Change to cast(o.placed as text)"),
        "select cast(o.placed as text) || 'x' from orders o"
    );
    assert_eq!(rewritten("select 'one |two'", "Split the text here"), "select 'one ' || 'two'");
    assert_eq!(rewritten("select 'on|e ' || 'two'", "Join the two texts"), "select 'one two'");
    assert_eq!(
        rewritten("select name ~ '^a|b' from customers", "Split the text here"),
        "select name ~ ('^a' || 'b') from customers"
    );
    assert_eq!(changed(Engine::Mysql, "select 'one |two'", "Split the text here"), "select concat('one ', 'two')");
}

#[test]
fn writes_lists_in_another_way() {
    let one = "select id, name, city from customers";
    let apart = "select id,\n       name,\n       city from customers";
    assert_eq!(rewritten(&one.replace("select", "select|"), "Put each part of the list on its own line"), apart);
    assert_eq!(rewritten(&apart.replace("select", "select|"), "Put the list on one line"), one);
    assert_eq!(rewritten("select id,| name from customers", "Swap id and name"), "select name, id from customers");
    assert_eq!(
        rewritten("insert into customers (name,| city) values ('a', 'b'), ('c', 'd')", "Swap name and city"),
        "insert into customers (city, name) values ('b', 'a'), ('d', 'c')"
    );
    assert_eq!(
        rewritten("select count(*) from customers group by| city", "Add city to SELECT"),
        "select city, count(*) from customers group by city"
    );
}

#[test]
fn writes_a_table_that_is_missing() {
    let insert = "insert into visits (customer_id, page) values (1, '/')";
    assert_eq!(
        rewritten(&insert.replace("visits", "visits|"), "Write CREATE TABLE visits"),
        format!("create table visits (\n    customer_id integer,\n    page text\n);\n{insert}")
    );
}

/// The first candidates at the caret.
fn offered(text: &str) -> Vec<String> {
    let (text, offset) = at_caret(text);
    let own = [
        ("today", "SELECT * FROM ${orders} WHERE placed = ${CURRENT_DATE}"),
        ("selc", "SELECT count(DISTINCT ${}) FROM ${}"),
        ("recent", "placed > CURRENT_DATE - ${7}"),
    ];
    let own = own.map(|(name, text)| Template { name: name.into(), text: text.into() });
    let wishes = Wishes { templates: &own, ..Wishes::default() };
    let found = complete(Some(&shop()), wishes, Engine::Postgres, &text, offset).candidates;
    found.into_iter().map(|candidate| candidate.insert).collect()
}

/// The first candidate, for somebody who has changed how names are completed.
fn offered_with(names: Completing, catalog: &Catalog, engine: Engine, text: &str) -> String {
    let (text, offset) = at_caret(text);
    let wishes = Wishes { names, ..Wishes::default() };
    complete(Some(catalog), wishes, engine, &text, offset).candidates.remove(0).insert
}

/// The first candidates in one of the fields above the rows of `orders`.
fn offered_in_field(engine: Engine, clause: Clause, text: &str) -> Vec<String> {
    let (text, offset) = at_caret(text);
    let found = complete_clause(Some(&shop()), Wishes::default(), engine, ("public", "orders"), clause, &text, offset);
    assert_eq!(found.replace.end, offset);
    found.candidates.into_iter().map(|candidate| candidate.insert).collect()
}

#[test]
fn completes_the_fields_above_a_table() {
    let filter = |text: &str| offered_in_field(Engine::Postgres, Clause::Filter, text);
    assert_eq!(filter("|")[..4], ["id", "customer_id", "placed", "total"]);
    assert_eq!(filter("id > 1 AND pla|")[0], "placed");
    assert_eq!(filter("id > 1 an|")[0], "AND");
    assert_eq!(filter("id > 1 and total > 5 o|")[0], "or");
    let order = |text: &str| offered_in_field(Engine::Postgres, Clause::Order, text);
    assert_eq!(order("cust|, id")[0], "customer_id");
    assert_eq!(order("to|")[0], "total");
    assert_eq!(order("total de|")[0], "DESC");
    let mongo = |clause, text: &str| offered_in_field(Engine::MongoDb, clause, text);
    assert_eq!(mongo(Clause::Filter, "{pla|")[0], "placed");
    assert_eq!(mongo(Clause::Filter, "total: {$gt|")[..2], ["$gt", "$gte"]);
    assert_eq!(mongo(Clause::Order, "to|")[0], "total");
    assert_eq!(offered_in_field(Engine::DynamoDb, Clause::Filter, "cus|")[0], "\"customer_id\"");
}

#[test]
fn offers_joins_with_their_conditions() {
    assert_eq!(offered("SELECT * FROM customers c JOIN |")[0], "orders o ON o.customer_id = c.id");
    assert_eq!(offered("select * from orders join |")[0], "customers on customers.id = orders.customer_id");
    assert_eq!(offered("SELECT * FROM customers c JOIN orders o |")[0], "ON o.customer_id = c.id");
    // In quotes, a capital would be a part of the name.
    assert_eq!(offered("SELECT * FROM customers C JOIN orders O |")[0], "ON o.customer_id = c.id");
    assert_eq!(offered("SELECT * FROM customers c JOIN orders o ON | WHERE c.id = 1")[0], "o.customer_id = c.id");
}

#[test]
fn writes_a_short_name_behind_a_table() {
    let mut catalog = shop();
    for name in ["order_items", "OldNames", "tax_offices"] {
        catalog.schemas[0].tables.push(table(name, Vec::new(), Vec::new()));
    }
    let aliases = Completing { table_aliases: true, ..Completing::default() };
    let first = |engine: Engine, text: &str| offered_with(aliases, &catalog, engine, text);
    let postgres = |text: &str| first(Engine::Postgres, text);
    assert_eq!(postgres("select * from cust|"), "customers c");
    assert_eq!(postgres("select * from public.order_i|"), "order_items oi");
    assert_eq!(postgres("select * from oldn|"), "\"OldNames\" on2");
    assert_eq!(postgres("select * from tax|"), "tax_offices to2");
    // Every name in the statement counts.
    assert_eq!(postgres("select * from orders c where exists (select 1 from cust|)"), "customers c2");
    assert_eq!(postgres("select * from customers c join |"), "orders o on o.customer_id = c.id");
    assert_eq!(postgres("update cust| set name = 'a'"), "customers c");
    // There is one already, or the table is used by its own name.
    assert_eq!(postgres("select * from cust| x"), "customers");
    assert_eq!(postgres("select customers.name from cust|"), "customers");
    assert_eq!(postgres("insert into cust|"), "customers");
    // Some databases know none here, or want a word in front.
    assert_eq!(first(Engine::SqlServer, "DELETE FROM cust|"), "customers");
    assert_eq!(first(Engine::Sqlite, "DELETE FROM cust|"), "customers AS c");
}

/// The shop, and a second schema with a table and a function.
fn two_schemas() -> Catalog {
    let mut catalog = shop();
    let routine = |name: &str| Routine {
        name: name.into(),
        arguments: "day date".into(),
        kind: RoutineKind::Function,
        is_table: false,
    };
    catalog.schemas[0].routines.push(routine("tax_of"));
    let tables = vec![table("Offices", vec![column("id", "integer")], Vec::new())];
    catalog.schemas.push(Schema {
        name: "staff".into(),
        tables,
        routines: vec![routine("days_off")],
        ..Schema::default()
    });
    catalog
}

#[test]
fn names_have_their_schema_as_it_is_set() {
    let first = |qualify, text: &str| {
        offered_with(Completing { qualify, ..Completing::default() }, &two_schemas(), Engine::Postgres, text)
    };
    assert_eq!(first(Qualify::WhereNeeded, "select * from cus|"), "customers");
    assert_eq!(first(Qualify::WhereNeeded, "select * from off|"), "staff.\"Offices\"");
    assert_eq!(first(Qualify::Always, "select * from cus|"), "public.customers");
    assert_eq!(first(Qualify::Always, "select * from public.cus|"), "customers");
    assert_eq!(first(Qualify::Always, "select tax|"), "public.tax_of()");
    assert_eq!(
        first(Qualify::Always, "select * from customers join |"),
        "public.orders on orders.customer_id = customers.id"
    );
    assert_eq!(first(Qualify::Never, "select * from off|"), "\"Offices\"");
    assert_eq!(first(Qualify::Never, "select days|"), "days_off()");
}

#[test]
fn names_come_from_the_current_schema_only_if_it_is_set() {
    let offered = |all_schemas, text: &str| {
        let (text, offset) = at_caret(text);
        let wishes = Wishes { names: Completing { all_schemas, ..Completing::default() }, ..Wishes::default() };
        let found = complete(Some(&two_schemas()), wishes, Engine::Postgres, &text, offset).candidates;
        found.into_iter().map(|candidate| candidate.insert).collect::<Vec<_>>()
    };
    assert_eq!(offered(true, "select * from |")[..5], ["customers", "orders", "public", "staff", "staff.\"Offices\""]);
    // The way into the other schema stays open.
    assert_eq!(offered(false, "select * from |"), ["customers", "orders", "public", "staff"]);
    assert_eq!(offered(false, "select * from staff.|")[0], "\"Offices\"");
    assert!(!offered(false, "select days|").contains(&"staff.days_off()".to_owned()));
}

#[test]
fn finds_names_only_in_their_own_case_if_it_is_set() {
    let names = Completing { match_case: true, ..Completing::default() };
    let first = |text: &str| offered_with(names, &two_schemas(), Engine::Postgres, text);
    assert_eq!(first("select * from o|"), "orders");
    assert_eq!(first("select * from O|"), "staff.\"Offices\"");
    // Keywords and functions are the same in any case.
    assert_eq!(first("SEL|"), "SELECT");
    assert_eq!(first("SELECT TAX|"), "tax_of()");
}

#[test]
fn candidates_are_sorted_and_written_as_it_is_set() {
    let (text, offset) = at_caret("select | from orders");
    let names = Completing { by_name: true, ..Completing::default() };
    let found = complete(Some(&shop()), Wishes { names, ..Wishes::default() }, Engine::Postgres, &text, offset);
    let labels: Vec<_> = found.candidates.iter().map(|candidate| candidate.label.to_lowercase()).collect();
    assert!(labels.contains(&"customer_id".to_owned()) && labels.is_sorted(), "{labels:?}");

    let names = Completing { parentheses: false, ..Completing::default() };
    let first = |text: &str| offered_with(names, &two_schemas(), Engine::Postgres, text);
    assert_eq!(first("select tax|"), "tax_of");
    assert_eq!(first("select coal|"), "coalesce");
}

#[test]
fn offers_short_names_behind_a_table() {
    assert_eq!(offered("select * from customers |")[..3], ["c", "cus", "join"]);
    assert_eq!(offered("select * from customers as |"), ["c", "cus"]);
    assert_eq!(offered("select * from orders c join customers |")[3..5], ["c2", "cus"]);
    // It would be in the way of `ORDER BY`.
    assert!(!offered("select * from orders |").contains(&"ord".to_owned()));
    assert_eq!(offered("update customers |")[..3], ["set", "c", "cus"]);
}

#[test]
fn offers_the_columns_of_every_source() {
    assert_eq!(offered("SELECT s.| FROM (SELECT id, count(*) AS n FROM orders GROUP BY id) s"), ["id", "n", "id, s.n"]);
    assert_eq!(offered("WITH big AS (SELECT total AS much FROM orders) SELECT | FROM big")[0], "much");
    // Only one that is in both tables needs the name of its table.
    let both = offered("SELECT | FROM customers c JOIN orders o ON true");
    assert_eq!(both[1..6], ["c.id", "name", "city", "o.id", "customer_id"]);
    assert_eq!(offered("INSERT INTO customers (name, |) VALUES ('Ada')"), ["id, city", "id", "city"]);
    // Behind a `UNION`, there is only its result.
    let sorted = offered("select id as nr, name from customers union select id, city from customers order by |");
    assert_eq!(sorted[..3], ["nr", "name", "abort"]);
}

/// The first candidate for another database than PostgreSQL.
fn first(engine: Engine, text: &str) -> String {
    offered_with(Completing::default(), &shop(), engine, text)
}

#[test]
fn completes_every_part_of_a_merge() {
    let merge = |end: &str| {
        let start = "MERGE INTO customers c USING (SELECT customer_id, placed FROM orders) o ON";
        offered(&format!("{start} {end}")).remove(0)
    };
    assert_eq!(merge("|"), "o.customer_id = c.id");
    assert_eq!(merge("c.id = o.cu|"), "customer_id");
    assert_eq!(merge("c.id = o.customer_id WHEN |"), "MATCHED");
    assert_eq!(merge("c.id = o.customer_id WHEN MATCHED THEN |"), "UPDATE SET");
    assert_eq!(merge("c.id = o.customer_id WHEN MATCHED THEN UPDATE SET na| = 'x'"), "name");
    assert_eq!(merge("c.id = o.customer_id WHEN NOT MATCHED THEN INSERT (name) VALUES (pla|)"), "placed");
    let text =
        "MERGE customers WITH (HOLDLOCK) AS c USING orders AS o ON c.id = o.id WHEN MATCHED THEN UPDATE SET c.na| = 1";
    assert_eq!(first(Engine::SqlServer, text), "name");
}

#[test]
fn completes_the_rows_that_a_change_sees() {
    let insert = "INSERT INTO customers (id, name) VALUES (1, 'a') ON CONFLICT";
    assert_eq!(offered(&format!("{insert} (na|) DO NOTHING"))[0], "name");
    assert_eq!(offered(&format!("{insert} (id) DO UPDATE SET name = exc|"))[0], "excluded");
    assert_eq!(first(Engine::SqlServer, "DELETE FROM orders OUTPUT del|"), "deleted");
    assert_eq!(first(Engine::SqlServer, "INSERT INTO customers (name) OUTPUT inserted.na| VALUES ('a')"), "name");
    let update = "UPDATE orders o JOIN customers c ON c.id = o.customer_id SET";
    assert_eq!(first(Engine::Mysql, &format!("{update} c.na| = 'a'")), "name");
}

#[test]
fn completes_columns_that_only_the_statement_names() {
    assert_eq!(offered("SELECT g.| FROM generate_series(1, 3) AS g(day)")[0], "day");
    assert_eq!(offered("SELECT v.t| FROM (VALUES (1, 'a')) AS v(number, title)")[0], "title");
    assert_eq!(offered("WITH a AS (SELECT count(*) FROM orders) SELECT | FROM a")[0], "count");
    let join = "WITH a AS (SELECT id AS customer FROM customers) SELECT * FROM a JOIN orders o ON |";
    assert_eq!(offered(join)[0], "o.customer_id = a.customer");
}

#[test]
fn completes_types_where_one_has_to_come() {
    for text in [
        "SELECT placed::te| FROM orders",
        "SELECT CAST(placed AS te|) FROM orders",
        "CREATE TABLE notes (id int, body te|)",
        "ALTER TABLE orders ADD COLUMN body te|",
        "ALTER TABLE orders ALTER COLUMN placed TYPE te|",
    ] {
        assert_eq!(offered(text)[0], "text", "{text}");
    }
    assert_eq!(first(Engine::Mysql, "SELECT CAST(id AS |) FROM orders"), "signed");
}

#[test]
fn completes_statements_about_a_table() {
    assert_eq!(offered("CREATE INDEX ON ord|")[0], "orders");
    assert_eq!(offered("CREATE INDEX ON orders USING btree (pla|)")[0], "placed");
    assert_eq!(offered("GRANT SELECT ON cus| TO somebody")[0], "customers");
}

#[test]
fn offers_what_follows_in_parentheses() {
    assert_eq!(offered("SELECT count(*) OVER (|) FROM orders")[0], "PARTITION BY");
    assert_eq!(offered("SELECT count(*) OVER (PARTITION BY id |) FROM orders")[0], "ORDER BY");
    assert_eq!(offered("SELECT * FROM orders ORDER BY (placed i|)")[0], "IS NULL");
    assert_eq!(offered("SELECT * FROM orders ORDER BY placed NULLS |"), ["FIRST", "LAST"]);
}

#[test]
fn replaces_the_quotes_around_the_caret() {
    let written = |engine: Engine, text: &str| {
        let (text, offset) = at_caret(text);
        let mut completion = complete(Some(&shop()), Wishes::default(), engine, &text, offset);
        let name = completion.candidates.remove(0).insert;
        format!("{}{name}{}", &text[..completion.replace.start], &text[completion.replace.end..])
    };
    assert_eq!(
        written(Engine::Postgres, "select id from \"cu|\" where id = 1"),
        "select id from customers where id = 1"
    );
    assert_eq!(written(Engine::Mysql, "select `ci|` from customers"), "select city from customers");
    assert_eq!(written(Engine::SqlServer, "select c.[|] from customers c"), "select c.id from customers c");
}

/// Each engine reserves words of its own, and only those need quotes.
#[test]
fn offers_names_that_run_as_they_are() {
    let names = ["user", "rank", "convert", "raise", "note"];
    let inserted = |engine: Engine| {
        let mut catalog = shop();
        catalog.schemas[0].tables = names.map(|name| table(name, Vec::new(), Vec::new())).into();
        let found = |name: &str| {
            let text = format!("SELECT * FROM {name}");
            complete(Some(&catalog), Wishes::default(), engine, &text, text.len()).candidates.remove(0).insert
        };
        names.map(found)
    };
    assert_eq!(inserted(Engine::Postgres), ["\"user\"", "rank", "convert", "raise", "note"]);
    assert_eq!(inserted(Engine::Mysql), ["user", "`rank`", "`convert`", "raise", "note"]);
    assert_eq!(inserted(Engine::Sqlite), ["user", "rank", "convert", "\"raise\"", "note"]);
    assert_eq!(inserted(Engine::SqlServer), ["[user]", "rank", "[convert]", "raise", "note"]);
}

#[test]
fn offers_the_routines_of_a_schema_behind_its_name() {
    let first = |engine: Engine, text: &str| {
        let (text, offset) = at_caret(text);
        complete(Some(&stock()), Wishes::default(), engine, &text, offset).candidates[0].insert.clone()
    };
    for engine in [Engine::Postgres, Engine::SqlServer] {
        assert_eq!(first(engine, "select public.ta|"), "tax()");
        assert_eq!(first(engine, "select public.ta|(price, 1) from stock"), "tax");
    }
    assert_eq!(first(Engine::Postgres, "call public.re|"), "restock()");
}

#[test]
fn offers_the_function_of_the_default_schema_first() {
    let mut catalog = stock();
    let archive = Schema {
        name: "archive".into(),
        tables: Vec::new(),
        routines: catalog.schemas[0].routines.clone(),
        ..Schema::default()
    };
    catalog.schemas.insert(0, archive);
    let offered = complete(Some(&catalog), Wishes::default(), Engine::Postgres, "select tax", 10).candidates;
    let inserts: Vec<&str> = offered.iter().map(|candidate| &*candidate.insert).take(2).collect();
    assert_eq!(inserts, ["tax()", "archive.tax()"]);
}

#[test]
fn offers_what_a_session_can_go_into() {
    let catalog = Catalog {
        left_out: vec!["mysql".into()],
        databases: vec!["crm".into(), "my-shop".into(), "master".into()],
        ..shop()
    };
    let used = |engine: Engine, text: &str| -> Vec<String> {
        let (text, offset) = at_caret(text);
        let completion = complete(Some(&catalog), Wishes::default(), engine, &text, offset);
        assert_eq!(completion.letters, 0);
        completion.candidates.into_iter().map(|candidate| candidate.insert).collect()
    };
    assert_eq!(used(Engine::Mysql, "select 1;\nuse |"), ["public", "mysql"]);
    assert_eq!(used(Engine::Mysql, "USE my|;\nselect 1"), ["mysql"]);
    assert_eq!(used(Engine::MongoDb, "use my|"), ["mysql"]);
    assert_eq!(used(Engine::SqlServer, "select 1\ngo\nuse |"), ["crm", "[my-shop]", "master"]);
    assert_eq!(used(Engine::Cockroach, "use my|"), ["\"my-shop\""]);
}

#[test]
fn offers_what_the_shell_can_show() {
    let shown = |text: &str| -> Vec<String> {
        let (text, offset) = at_caret(text);
        let completion = complete(None, Wishes::default(), Engine::MongoDb, &text, offset);
        completion.candidates.into_iter().map(|candidate| candidate.insert).collect()
    };
    assert_eq!(shown("sho|"), ["show collections", "show dbs", "show users", "show roles"]);
    assert_eq!(shown("show |"), ["collections", "dbs", "users", "roles"]);
    assert_eq!(shown("db.orders.find({})\nshow c|"), ["collections"]);
}

#[test]
fn offers_the_next_words_and_whole_statements() {
    assert_eq!(offered("SELECT * |")[0], "FROM");
    assert_eq!(offered("select * from orders wh|")[0], "where");
    assert_eq!(offered("UPDATE orders |")[0], "SET");
    assert_eq!(offered("INSERT INTO customers |")[0], "(name, city) VALUES (name, city)");
    assert!(offered("selw|").contains(&"select * from  where ".to_owned()));
}

#[test]
fn offers_what_can_be_done_with_a_name() {
    assert_eq!(offered("orders.fr|")[0], "select * from orders");
    assert_eq!(offered("orders.jo|"), ["select * from orders join customers on customers.id = orders.customer_id"]);
    assert_eq!(offered("ORDERS.UPDATE|")[0], "UPDATE orders SET  =  WHERE id = ");
    assert_eq!(offered("customers.ins|"), ["insert into customers (name, city) values (name, city)"]);
    assert_eq!(offered("select o.placed.cast| from orders o"), ["cast(o.placed as )"]);
    assert_eq!(offered("SELECT * FROM orders WHERE total.bet|"), ["total BETWEEN  AND "]);
}

#[test]
fn offers_what_fits_into_a_routine() {
    let offered = |step: &str| {
        offered(&format!(
            "create function f(p_city text) returns int language plpgsql as $$\ndeclare\n  amount int;\n  \
             buyer customers%rowtype;\nbegin\n  {step}\n  return 1;\nend $$;"
        ))
    };
    assert_eq!(offered("amo|")[0], "amount");
    assert_eq!(offered("amount := buyer.c|;"), ["city"]);
    assert_eq!(offered("select count(*) into am| from orders;"), ["amount"]);
    assert_eq!(offered("perform 1 from customers where city = p_|;")[0], "p_city");
    assert_eq!(offered("whi|")[0], "while  loop\n    \nend loop;");
    assert_eq!(offered("raise n|")[0], "notice");
}

#[test]
fn offers_the_templates_of_the_user() {
    assert_eq!(offered("select 1; today|")[0], "SELECT * FROM orders WHERE placed = CURRENT_DATE");
    assert_eq!(offered("select * from orders where recen|"), ["placed > CURRENT_DATE - 7"]);
    // This one replaces a built-in template.
    assert_eq!(offered("selc|"), ["SELECT count(DISTINCT ) FROM "]);
}

#[test]
fn knows_the_sql_in_a_string() {
    let mut sql = "do $$ begin execute 'select * from customers where |'; end $$".to_owned();
    assert_eq!(offered(&sql)[0], "id");
    // A quote in a string is written twice.
    let mut quoted = shop();
    quoted.schemas[0].tables.push(table("it's", vec![column("id", "integer")], Vec::new()));
    let names = Completing::default();
    sql = "execute 'select * from it|'".into();
    assert_eq!(offered_with(names, &quoted, Engine::Postgres, &sql), "\"it''s\"");
    let (sql, offset) = at_caret("execute 'select total from ord|ers where id = ' || 5");
    let (place, about) = describe(Some(&shop()), Engine::Postgres, &sql, offset).unwrap();
    assert!(&sql[place] == "orders" && about.starts_with("Table **orders** in public"), "{about}");
}

#[test]
fn finds_every_usage_of_a_variable() {
    assert_eq!(
        marked(
            "create function f() returns int language plpgsql as $$ declare n int; begin select count(*) into n| from \
             orders where total > n; return n; end $$; select n from t"
        ),
        "create function f() returns int language plpgsql as $$ declare [n] int; begin select count(*) into [n] from \
         orders where total > [n]; return [n]; end $$; select n from t"
    );
}

#[test]
fn describes_names() {
    let about = |text: &str| {
        let (text, offset) = at_caret(text);
        let (place, about) = describe(Some(&shop()), Engine::Postgres, &text, offset).expect("a name");
        (text[place].to_owned(), about.replace("\n\n", "\n").replace("```", ""))
    };
    let orders = "id           integer, primary key, numbered\ncustomer_id  integer → customers.id\n\
                  placed       date\ntotal        numeric, generated";
    let table = format!("Table **orders** in public\ntext\n{orders}\n");
    assert_eq!(about("SELECT * FROM ord|ers"), ("orders".into(), table.clone()));
    assert_eq!(about("SELECT o|.id FROM orders o"), ("o".into(), table));
    let column = "Column **name** of customers\ntext\ntext, not null\n".to_owned();
    assert_eq!(about("SELECT c.na|me FROM customers c"), ("name".into(), column));
    let query = "Columns of **s**\ntext\nid  integer\nn\n".to_owned();
    assert_eq!(about("SELECT s|.n FROM (SELECT id, count(*) AS n FROM orders GROUP BY id) s"), ("s".into(), query));
    assert_eq!(about("SELECT rou|nd(1.5)"), ("round".into(), "text\nround(number [, digits])\n".into()));
}

#[test]
fn names_the_column_of_every_value() {
    let shown = |text: &str| {
        let mut shown = text.to_owned();
        for hint in hints(Some(&shop()), Engine::Postgres, text).into_iter().rev() {
            shown.insert_str(hint.offset, &hint.text);
        }
        shown
    };
    assert_eq!(
        shown("INSERT INTO customers (name, city) VALUES ('Ada', 'Oslo'), (upper('b'), NULL)"),
        "INSERT INTO customers (name, city) VALUES (name:'Ada', city:'Oslo'), (name:upper('b'), city:NULL)"
    );
    assert_eq!(
        shown("INSERT INTO customers SELECT 7, c.name, 'Oslo' FROM customers c"),
        "INSERT INTO customers SELECT id:7, c.name, city:'Oslo' FROM customers c"
    );
}

#[test]
fn offers_all_columns_at_once() {
    assert_eq!(offered("SELECT | FROM orders")[0], "id, customer_id, placed, total");
    assert_eq!(offered("SELECT total, | FROM orders")[0], "id, customer_id, placed");
    assert_eq!(
        offered("SELECT | FROM customers c JOIN orders o ON o.customer_id = c.id")[0],
        "c.id, name, city, o.id, customer_id, placed, total"
    );
    assert_eq!(offered("SELECT c.| FROM customers c").last().unwrap(), "id, c.name, c.city");
    // The server calculates the total.
    assert_eq!(offered("INSERT INTO orders (|)")[0], "id, customer_id, placed");
    assert_eq!(offered("SELECT city, lower(name), count(*), 1 FROM customers GROUP BY |")[0], "city, lower(name)");
}

#[test]
fn knows_the_names_of_clickhouse() {
    let problems = |text: &str| problems(Engine::ClickHouse, text);
    for text in [
        // A value has a name from there on, also in front of its place and in a condition.
        "WITH 'Seoul' AS place SELECT name FROM customers WHERE city = place",
        "SELECT (id + 1 AS next) * 2, next FROM customers WHERE next > 3",
        "SELECT id + 1 AS n FROM customers WHERE n > 1 GROUP BY n WITH TOTALS HAVING n < 9 ORDER BY n WITH FILL STEP 1",
        "SELECT arrayMap(x -> x + id, [1, 2]), arrayFilter((a, b) -> a > b, [1], [2]) FROM customers",
        "SELECT tag FROM customers ARRAY JOIN splitByChar(',', name) AS tag",
        "SELECT * EXCEPT (city) FROM customers PREWHERE id > 1",
        "SELECT _part, city.size0 FROM customers",
        "SELECT quantile(0.9)(id), uniq(name, city) FROM customers",
        "SELECT c.name FROM customers c PASTE JOIN orders o",
    ] {
        assert_eq!(problems(text), [] as [&str; 0], "{text}");
    }
    assert_eq!(problems("SELECT nme FROM customers"), ["nme: There is no column nme."]);
    // It looks at the case of each letter.
    assert_eq!(problems("SELECT Name FROM customers"), ["Name: ClickHouse only finds this column as name."]);
    assert_eq!(fixed(Engine::ClickHouse, "SELECT id FROM Customers"), "SELECT id FROM customers");
    assert_eq!(problems("SELECT x -> x + 1, x FROM customers"), ["x: There is no column x."]);
}

#[test]
fn knows_the_names_of_duckdb_that_are_no_columns() {
    for text in [
        "SELECT list_transform([1, 2], lambda x: x + id) FROM customers",
        "SELECT list_reduce([1, 2], lambda total, n: total + n) FROM customers",
        "SELECT [n * 2 FOR n IN [1, 2] IF n > 1] FROM customers",
        // A field of a value, as far as anyone can tell.
        "SELECT city.zip, c.city.zip FROM customers c",
    ] {
        assert_eq!(problems(Engine::DuckDb, text), [] as [&str; 0], "{text}");
    }
    assert_eq!(problems(Engine::DuckDb, "SELECT cty.zip FROM customers"), ["cty: Nothing in FROM is called cty."]);
}

/// The shop as Oracle keeps it, which writes every name in capitals that has no quotes.
fn shop_of_oracle() -> Catalog {
    let mut catalog = shop();
    catalog.default_schema = Some("SHOP".into());
    let schema = &mut catalog.schemas[0];
    schema.name = "SHOP".into();
    for table in &mut schema.tables {
        let keys = table.foreign_keys.iter_mut();
        let of_keys = keys.flat_map(|key| key.columns.iter_mut().chain(&mut key.target_columns));
        let names = table.columns.iter_mut().map(|column| &mut column.name).chain(of_keys);
        names.chain([&mut table.name]).for_each(|name| name.make_ascii_uppercase());
        for key in &mut table.foreign_keys {
            (key.target_schema, key.target_table) = ("SHOP".into(), "CUSTOMERS".into());
        }
    }
    schema.tables.push(table("Odd Names", vec![column("Key", "NUMBER")], Vec::new()));
    catalog
}

#[test]
fn knows_the_names_of_oracle() {
    let catalog = shop_of_oracle();
    let problems = |text: &str| -> Vec<String> {
        let found = check(Some(&catalog), Engine::Oracle, text, false).into_iter();
        found.map(|problem| format!("{}: {}", &text[problem.range], problem.message)).collect()
    };
    for text in [
        "select c.name, o.\"TOTAL\" from customers c join Orders o on o.customer_id = c.id where rownum <= 5",
        "SELECT c.name FROM customers c, orders o WHERE o.customer_id(+) = c.id",
        "SELECT rowid, ora_rowscn, SYSDATE, USER FROM customers",
        "SELECT LEVEL, SYS_CONNECT_BY_PATH(name, '/') FROM customers START WITH id = 1 CONNECT BY PRIOR id = id + 1",
        "SELECT LISTAGG(name, ',') WITHIN GROUP (ORDER BY id), MAX(name) KEEP (DENSE_RANK LAST ORDER BY id) FROM customers",
        "SELECT \"Key\" FROM \"Odd Names\"",
    ] {
        assert_eq!(problems(text), [] as [&str; 0], "{text}");
    }
    assert_eq!(problems("SELECT nme FROM customers"), ["nme: There is no column NME."]);
    assert_eq!(problems("SELECT key FROM \"Odd Names\"").len(), 1);
    let unnamed = "CREATE TABLE totals AS SELECT id + 1 FROM customers";
    assert_eq!(problems(unnamed), ["id + 1: Oracle needs a name for this column. Give it one with AS."]);
}

#[test]
fn completes_the_sql_of_oracle() {
    let (catalog, aliases) = (shop_of_oracle(), Completing { table_aliases: true, ..Completing::default() });
    let first = |text: &str| offered_with(Completing::default(), &catalog, Engine::Oracle, text);
    assert_eq!(first("SELECT * FROM cust|"), "CUSTOMERS");
    assert_eq!(first("SELECT * FROM odd|"), "\"Odd Names\"");
    assert_eq!(first("SELECT * FROM customers c JOIN orders o |"), "ON O.CUSTOMER_ID = C.ID");
    assert_eq!(first("SELECT nv|"), "nvl()");
    assert_eq!(first("BEGIN\n  UPDATE cust|"), "CUSTOMERS");
    // It allows no AS there.
    assert_eq!(offered_with(aliases, &catalog, Engine::Oracle, "SELECT * FROM cust|"), "CUSTOMERS c");
}
