//! Finding a name by some of its letters.

use ripgrip_db::find::fuzzy;

/// The name with brackets around the letters that were found.
fn marked(name: &str, typed: &str) -> Option<String> {
    let mut marked = name.to_owned();
    for place in fuzzy(name, typed)?.places.into_iter().rev() {
        marked.insert(place.end, ']');
        marked.insert(place.start, '[');
    }
    Some(marked)
}

#[test]
fn a_name_is_found_by_some_of_its_letters() {
    let cases = [
        ("@localhost", "ca", "@lo[ca]lhost"),
        ("categories", "ctgr", "[c]a[t]e[g]o[r]ies"),
        ("order_items", "oit", "[o]rder_[it]ems"),
        ("OrderItems", "order it", "[OrderIt]ems"),
        ("reorder_orders", "ord", "reorder_[ord]ers"),
        ("Größe_İd", "größe", "[Größe]_İd"),
        ("주문_상세", "주상", "[주]문_[상]세"),
    ];
    for (name, typed, expected) in cases {
        assert_eq!(marked(name, typed).as_deref(), Some(expected), "{typed} in {name}");
    }
    assert_eq!(marked("customers", "or"), None);

    let mut names = ["old_order", "open_orders", "reorder", "orders", "order"];
    names.sort_by_key(|name| fuzzy(name, "order").map(|found| found.rank));
    assert_eq!(names, ["order", "orders", "old_order", "open_orders", "reorder"]);
}
