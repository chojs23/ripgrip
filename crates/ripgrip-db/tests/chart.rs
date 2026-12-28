//! What a chart shows for some rows.

use ripgrip_db::{
    Column, Value, ValueKind,
    chart::{Axis, Chart, Colors, Combine, Group, Kind, Options, Role, Sheet, Title, Words, number_label},
};

fn column(name: &str, kind: ValueKind) -> Column {
    Column { name: name.into(), type_name: String::new(), kind, origin: None }
}

/// Reads rows such as `2026-01-01 | new | 12.5`. A column with a `#` has numbers.
fn rows(names: &str, text: &str) -> (Vec<Column>, Vec<Vec<Value>>) {
    let kind = |name: &str| if name.starts_with('#') { ValueKind::Number } else { ValueKind::Text };
    let columns: Vec<Column> =
        names.split('|').map(str::trim).map(|name| column(name.trim_start_matches('#'), kind(name))).collect();
    let value = |(text, column): (&str, &Column)| match (text.trim(), column.kind) {
        ("-", _) => Value::Null,
        (text, ValueKind::Number) => Value::Number(text.into()),
        (text, _) => Value::Text(text.into()),
    };
    let rows = text.lines().map(|line| line.split('|').zip(&columns).map(value).collect()).collect();
    (columns, rows)
}

fn sheet<'a>((columns, rows): &'a (Vec<Column>, Vec<Vec<Value>>)) -> Sheet<'a> {
    Sheet::new(columns, rows.iter().map(Vec::as_slice).collect())
}

/// Each place with the values of all series.
fn table(chart: &Chart) -> Vec<String> {
    let series = || chart.panels.iter().flat_map(|panel| &panel.series);
    let value = |value: Option<f64>| value.map_or_else(|| "-".into(), number_label);
    let line = |(index, label): (usize, &String)| {
        let values: Vec<String> = series().map(|series| value(series.values[index])).collect();
        format!("{label}: {}", values.join(" "))
    };
    chart.places.iter().map(|place| &place.label).enumerate().map(line).collect()
}

const WORDS: Words = Words { rows: "Rows", others: "Others", title: &title };

fn title(title: &Title) -> String {
    let combine = title.combine.map(|combine| format!("{combine:?} of ")).unwrap_or_default();
    let group = match title.group {
        Group::Exact | Group::Ranges => String::new(),
        group => format!("{group:?} of "),
    };
    let split = title.split.map(|column| format!(" and {column}")).unwrap_or_default();
    format!("{combine}{} by {group}{}{split}", title.what, title.x.unwrap_or("row"))
}

fn names(chart: &Chart) -> Vec<&str> {
    chart.panels.iter().flat_map(|panel| &panel.series).map(|series| series.name.as_str()).collect()
}

fn titles(chart: &Chart) -> Vec<&str> {
    chart.panels.iter().map(|panel| panel.title.as_str()).collect()
}

#[test]
fn draws_a_report_without_being_asked() {
    // Months with two values of different sizes.
    let report = rows("month | #orders | #revenue", "2026-02|40|90000.5\n2026-01|30|80000");
    let sheet = sheet(&report);
    let options = sheet.guess();
    let chart = sheet.draw(&options, &mut Colors::default(), &WORDS).unwrap();
    assert_eq!((options.kind, chart.role), (Kind::Line, Role::Time));
    assert_eq!(titles(&chart), ["orders by month", "revenue by month"]);
    assert_eq!(table(&chart), ["2026-01: 30 80,000", "2026-02: 40 90,000.5"]);
}

#[test]
fn draws_a_line_for_each_group() {
    let text = "2026-01-01|new|3\n2026-01-01|paid|5\n2026-01-02|new|4\n2026-01-02|paid|1\n2026-01-03|paid|2";
    let report = rows("day | status | #count", text);
    let sheet = sheet(&report);
    let options = sheet.guess();
    let chart = sheet.draw(&options, &mut Colors::default(), &WORDS).unwrap();
    assert_eq!((options.kind, names(&chart)), (Kind::Line, vec!["paid", "new"]));
    assert_eq!(table(&chart), ["2026-01-01: 5 3", "2026-01-02: 1 4", "2026-01-03: 2 -"]);
    assert_eq!(titles(&chart), ["count by day and status"]);
}

#[test]
fn puts_rows_together() {
    let text = "2026-01-30 09:00:00|10\n2026-02-02 10:30:00|5\n2026-01-31 23:59:59|1.5\n2026-02-05 08:00:00|2\n-|9";
    let orders = rows("created_at | #total", text);
    let sheet = sheet(&orders);
    let by = |group, combine| {
        let options =
            Options { kind: Kind::Bars, x: Some(0), group, y: vec![1], combine, split: None, separate: false };
        sheet.draw(&options, &mut Colors::default(), &WORDS).unwrap()
    };
    let days = by(Group::Day, Combine::Sum);
    let expected = ["30: 10", "31: 1.5"].map(|day| format!("2026-01-{day}")).into_iter();
    let expected = expected.chain(["01: 0", "02: 5", "03: 0", "04: 0", "05: 2"].map(|day| format!("2026-02-{day}")));
    assert_eq!(table(&days), expected.collect::<Vec<_>>());
    assert_eq!((titles(&days), days.left_out), (vec!["total by Day of created_at"], 1));
    let months = by(Group::Month, Combine::Average);
    assert_eq!(table(&months), ["2026-01: 5.75", "2026-02: 3.5"]);
    assert_eq!(titles(&months), ["Average of total by Month of created_at"]);
    assert_eq!(table(&by(Group::Week, Combine::Largest)), ["2026-01-26: 10", "2026-02-02: 5"]);
}

#[test]
fn puts_the_largest_names_first() {
    let text = "Lyon|1\nSeoul|4\n-|2\nSeoul|3\nOsaka|2.5";
    let cities = rows("city | #total", text);
    let sheet = sheet(&cities);
    let options = sheet.guess();
    let chart = sheet.draw(&options, &mut Colors::default(), &WORDS).unwrap();
    assert_eq!((options.kind, chart.role), (Kind::Bars, Role::Name));
    assert_eq!(table(&chart), ["Seoul: 7", "Osaka: 2.5", "<null>: 2", "Lyon: 1"]);
}

#[test]
fn draws_a_histogram_of_a_single_column() {
    let ages = rows("#age", "18\n21\n22\n25\n29\n41\n58");
    let sheet = sheet(&ages);
    let options = sheet.guess();
    let chart = sheet.draw(&options, &mut Colors::default(), &WORDS).unwrap();
    assert_eq!((options.kind, options.group), (Kind::Bars, Group::Ranges));
    assert_eq!(table(&chart), ["10–20: 1", "20–30: 4", "30–40: 0", "40–50: 1", "50–60: 1"]);
    assert_eq!(titles(&chart), ["Rows by age"]);
}

#[test]
fn counts_with_the_numbers_in_texts() {
    let visits = rows("field | value | code", "2026-01-01|15|0420\n2026-01-02|22|0731");
    let sheet = sheet(&visits);
    assert_eq!(sheet.roles, [Role::Time, Role::Number, Role::Name]);
    let chart = sheet.draw(&sheet.guess(), &mut Colors::default(), &WORDS).unwrap();
    assert_eq!(table(&chart), ["2026-01-01: 15", "2026-01-02: 22"]);
}

#[test]
fn draws_points_for_two_measurements() {
    let sizes = rows("#height | #weight", "180|80\n165|60\n180|75.5");
    let sheet = sheet(&sizes);
    let options = sheet.guess();
    let chart = sheet.draw(&options, &mut Colors::default(), &WORDS).unwrap();
    assert_eq!(options.kind, Kind::Points);
    assert_eq!(table(&chart), ["165: 60", "180: 80", "180: 75.5"]);
}

#[test]
fn keeps_the_colours_of_the_groups() {
    let text: Vec<String> = (0..10).map(|n| format!("2026-01-01|g{n}|{}", 10 - n)).collect();
    let all = rows("day | group | #count", &text.join("\n"));
    let some = rows("day | group | #count", &text[1..3].join("\n"));
    let x = Some(0);
    let (group, y, combine) = (Group::Exact, vec![2], Combine::Sum);
    let options = Options { kind: Kind::Bars, x, group, y, combine, split: Some(1), separate: false };
    let mut colors = Colors::default();
    let mut series = |rows| {
        let chart = sheet(rows).draw(&options, &mut colors, &WORDS).unwrap();
        chart.panels[0].series.iter().map(|series| (series.name.clone(), series.color)).collect::<Vec<_>>()
    };
    let first = series(&all);
    assert_eq!(first.len(), 8);
    assert_eq!(first[7], ("Others".into(), None));
    assert_eq!(series(&some), first[1..3]);
}

#[test]
fn marks_the_axes_with_round_numbers_and_dates() {
    let labels = |axis: Axis| axis.ticks.into_iter().map(|(_, label)| label).collect::<Vec<_>>();
    assert_eq!(labels(Axis::of_values(3., 87_000., true, 5)), ["0", "20K", "40K", "60K", "80K", "100K"]);
    assert_eq!(labels(Axis::of_values(-0.13, 0.31, true, 5)), ["-0.2", "-0.1", "0", "0.1", "0.2", "0.3", "0.4"]);
    assert_eq!(labels(Axis::of_values(998., 1003., false, 5)), ["998", "999", "1000", "1001", "1002", "1003"]);
    // The distance between these two is the smallest number that there is.
    assert_eq!(labels(Axis::of_values(0., 5e-324, false, 2)), ["-1", "0", "1"]);
    let times = |low: &str, high: &str, most| {
        let at = |text| ripgrip_db::chart::time::parse(text).unwrap();
        labels(Axis::of_places(Role::Time, at(low), at(high), most))
    };
    assert_eq!(
        times("2026-01-05 09:10", "2026-01-05 12:20", 7),
        ["09:30", "10:00", "10:30", "11:00", "11:30", "12:00"]
    );
    assert_eq!(times("2026-01-30 20:00", "2026-02-01 05:00", 4), ["01-31", "12:00", "02-01"]);
    assert_eq!(times("2026-01-30", "2026-03-02", 6), ["02-02", "02-09", "02-16", "02-23", "03-02"]);
    assert_eq!(times("2025-11-20", "2026-12-26", 5), ["2026-01", "2026-04", "2026-07", "2026-10"]);
    assert_eq!(times("1996-07-01", "2026-12-26", 4), ["2000", "2010", "2020"]);
}
