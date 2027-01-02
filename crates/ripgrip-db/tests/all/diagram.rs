//! Diagrams are made from a catalog alone, so these need no database.

use ripgrip_db::{
    Catalog, ColumnInfo, ForeignKey, Index, Schema, Table, TableKind,
    diagram::{Diagram, Scope},
};

/// Each of the `parents` gets a column that refers to it.
fn table(name: &str, columns: usize, parents: &[&str]) -> Table {
    let column = |name: String, primary_key: bool| ColumnInfo {
        name,
        type_name: "bigint".into(),
        primary_key,
        ..ColumnInfo::default()
    };
    let foreign_keys = parents.iter().map(|parent| ForeignKey {
        name: format!("{name}_{parent}"),
        columns: vec![format!("{parent}_id")],
        target_schema: "shop".into(),
        target_table: (*parent).into(),
        target_columns: vec!["id".into()],
        ..ForeignKey::default()
    });
    let keys = parents.iter().map(|parent| column(format!("{parent}_id"), false));
    let others = (0..columns).map(|index| column(format!("column_{index}"), false));
    Table {
        name: name.into(),
        kind: TableKind::Table,
        comment: None,
        foreign_keys: foreign_keys.collect(),
        checks: Vec::new(),
        virtual_keys: Vec::new(),
        sorted_by: None,
        is_brief: false,
        columns: [column("id".into(), true)].into_iter().chain(keys).chain(others).collect(),
        indexes: Vec::new(),
    }
}

fn catalog(tables: Vec<Table>) -> Catalog {
    let schema = Schema { name: "shop".into(), tables, ..Schema::default() };
    Catalog { schemas: vec![schema], ..Catalog::default() }
}

#[test]
fn many_tables_that_refer_to_one_stay_close_to_it() {
    let names: Vec<String> = (0..80).map(|index| format!("things_{index}")).collect();
    let things = names.iter().map(|name| table(name, 5, &["users"]));
    let tables = [table("users", 5, &[])].into_iter().chain(things).collect();
    let diagram = Diagram::new(&catalog(tables), &Scope::Schema("shop".into()), false);
    let (_, (width, height)) = diagram.extent();
    assert!(height < width, "{width} x {height}");
}

/// There is a table that many others refer to, two that refer to each other, one that refers
/// to itself, and some that stand alone.
#[test]
fn arranges_the_tables_of_a_schema() {
    let mut tables = vec![
        table("users", 5, &[]),
        table("staff", 3, &["users", "stores"]),
        table("stores", 2, &["staff"]),
        table("categories", 1, &["categories"]),
        table("products", 9, &["categories", "stores"]),
        table("settings", 4, &[]),
    ];
    for index in 0..40 {
        let parents: &[&str] = if index % 4 == 0 { &["users", "products"] } else { &["users"] };
        tables.push(table(&format!("things_{index}"), index % 11, parents));
        tables.push(table(&format!("log_{index}"), index % 7, &[]));
    }
    let diagram = Diagram::new(&catalog(tables), &Scope::Schema("shop".into()), false);
    assert_eq!((diagram.boxes.len(), diagram.links.len()), (86, 56));
    for (index, a) in diagram.boxes.iter().enumerate() {
        for b in &diagram.boxes[index + 1..] {
            let beside = a.x + a.width <= b.x || b.x + b.width <= a.x;
            assert!(beside || a.y + a.height <= b.y || b.y + b.height <= a.y, "{} covers {}", a.title, b.title);
        }
    }
    let x = |name: &str| diagram.boxes.iter().find(|table| table.title == name).unwrap().x;
    assert!(x("users") < x("things_0") && x("categories") < x("products") && x("products") < x("things_0"));
}

#[test]
fn shows_the_keys_of_a_table_and_its_neighbours_as_a_picture() {
    let tables = vec![
        table("countries", 2, &[]),
        table("customers", 3, &["countries"]),
        table("orders", 3, &["customers"]),
        table("items <all>", 3, &["orders"]),
    ];
    let scope = Scope::Table { schema: "shop".into(), table: "customers".into() };
    let mut diagram = Diagram::new(&catalog(tables), &scope, true);
    let boxes: Vec<(&str, usize)> = diagram.boxes.iter().map(|table| (&*table.title, table.rows.len())).collect();
    assert_eq!(boxes, [("countries", 1), ("customers", 2), ("orders", 2)]);

    diagram.move_box(2, -400., 50.);
    let picture = diagram.to_svg();
    assert!(picture.contains(">customers_id</text>") && picture.contains("<title>orders_customers</title>"));
    assert!(picture.contains("viewBox=\"-424.0 "));
}

#[test]
fn a_key_that_only_the_user_knows_is_dashed() {
    let mut tables =
        vec![table("customers", 1, &[]), table("orders", 1, &["customers"]), table("visits", 1, &["customers"])];
    let visits = &mut tables[2];
    visits.virtual_keys = std::mem::take(&mut visits.foreign_keys);
    let diagram = Diagram::new(&catalog(tables), &Scope::Schema("shop".into()), false);
    let is_dashed = |name: &str| diagram.links.iter().find(|link| link.name == name).unwrap().is_virtual;
    assert!(is_dashed("visits_customers") && !is_dashed("orders_customers"));
    assert_eq!(diagram.to_svg().matches("stroke-dasharray").count(), 1);
}

#[test]
fn becomes_a_text_that_mermaid_draws() {
    let mut tables =
        vec![table("customers", 0, &[]), table("carts", 0, &["customers"]), table("orders", 0, &["customers"])];
    let customers = &mut tables[0].columns;
    customers.push(ColumnInfo {
        name: "größe m²".into(),
        type_name: "character varying(80)".into(),
        ..customers[0].clone()
    });
    customers[1].primary_key = false;
    // A cart belongs to one customer, and each customer has only one.
    tables[1].columns[1].not_null = true;
    tables[1].indexes.push(Index { unique: true, columns: vec!["customers_id".into()], ..Index::default() });
    tables[2].columns[1].type_name = "enum('new','paid')".into();
    let diagram = Diagram::new(&catalog(tables), &Scope::Schema("shop".into()), false);
    let text = r#"erDiagram
    "customers" {
        bigint id PK
        character_varying(80) größe_m "größe m²"
    }
    "carts" {
        bigint id PK
        bigint customers_id FK
    }
    "orders" {
        bigint id PK
        enum customers_id FK
    }
    "carts" |o--|| "customers" : "carts_customers"
    "orders" }o--o| "customers" : "orders_customers"
"#;
    assert_eq!(diagram.to_mermaid(), text);
}
