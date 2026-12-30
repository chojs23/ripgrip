//! The rows for indexes, foreign keys and checks.

use gpui_kit::{
    App, Context, Div, SharedString, Window,
    assets::IconName,
    component::{h_flex, v_flex},
    div,
    prelude::*,
};
use ripgrip_db::{Check, Deferral, Engine, ForeignKey, Index, IndexDetails, KeyRules, OnChange};

use super::{Field, MAX_CHOICES, TableForm, choices, remove_button};
use crate::{
    language::tr,
    theme::{code_font, dp, palette},
    widgets::{choice, small_text, toggle_button},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IndexKind {
    Plain,
    Unique,
    /// `UNIQUE` as a rule of the table, where that is something else.
    Constraint,
}

impl IndexKind {
    fn label(self) -> &'static str {
        match self {
            Self::Plain => tr!("Index"),
            Self::Unique => tr!("Unique Index"),
            Self::Constraint => tr!("Unique Key"),
        }
    }
}

pub(super) struct IndexRow {
    pub id: usize,
    /// One that the table has.
    existing: Option<Index>,
    /// Whether it can only be kept or dropped.
    is_fixed: bool,
    pub name: Field,
    pub columns: Field,
    kind: IndexKind,
    method: String,
    pub include: Field,
    pub filter: Field,
    pub comment: Field,
    is_open: bool,
}

pub(super) struct KeyRow {
    pub id: usize,
    existing: Option<ForeignKey>,
    is_fixed: bool,
    pub name: Field,
    pub columns: Field,
    pub target: Field,
    pub target_columns: Field,
    rules: KeyRules,
}

pub(super) struct CheckRow {
    pub id: usize,
    pub name: Field,
    pub condition: Field,
    options: String,
}

/// Something that the table has, and that cannot be changed in place.
fn existing(name: &str, details: String, cx: &App) -> Div {
    h_flex()
        .flex_1()
        .min_w_0()
        .h(dp(30.))
        .gap(dp(8.))
        .font_family(code_font(cx))
        .child(div().flex_none().child(name.to_owned()))
        .child(div().min_w_0().truncate().text_color(palette(cx).text_muted).child(details))
}

/// The second line of a row, for what is seldom needed.
fn options_line() -> Div {
    h_flex().gap(dp(8.)).pl(dp(16.)).pr(dp(34.))
}

/// Words of SQL are the same in every language.
fn labeled(word: &'static str, field: impl IntoElement, cx: &App) -> Div {
    h_flex().flex_1().min_w_0().gap(dp(6.)).child(small_text(word, palette(cx).text_muted)).child(field)
}

fn usual_method(engine: Engine) -> &'static str {
    match engine {
        Engine::Postgres => "btree",
        Engine::SqlServer => "NONCLUSTERED",
        _ => "BTREE",
    }
}

impl TableForm {
    pub(super) fn add_index(&mut self, existing: Option<Index>, window: &mut Window, cx: &mut Context<Self>) {
        let index = existing.clone().unwrap_or_default();
        let details = &index.details;
        let mut field = |text: &str, hint| Field::new(text, hint, window, cx);
        let kind = match index.constraint && self.engine.has_unique_constraints() {
            true => IndexKind::Constraint,
            false if index.unique => IndexKind::Unique,
            false => IndexKind::Plain,
        };
        self.next_id += 1;
        self.indexes.push(IndexRow {
            id: self.next_id,
            is_fixed: existing.is_some() && self.fixed.contains(&index.name),
            name: field(&index.name, tr!("automatic name")),
            columns: field(&index.columns.join(", "), tr!("columns, such as: city, name")),
            kind,
            method: details.method.clone(),
            include: field(&details.include.join(", "), tr!("columns")),
            filter: field(&details.filter, ""),
            comment: field(&details.comment, ""),
            is_open: *details != IndexDetails::default(),
            existing,
        });
    }

    pub(super) fn add_key(&mut self, existing: Option<ForeignKey>, window: &mut Window, cx: &mut Context<Self>) {
        let key = existing.clone().unwrap_or_default();
        let is_here = key.target_schema.is_empty() || key.target_schema == self.schema;
        let target =
            if is_here { key.target_table.clone() } else { format!("{}.{}", key.target_schema, key.target_table) };
        let mut field = |text: &str, hint| Field::new(text, hint, window, cx);
        self.next_id += 1;
        self.keys.push(KeyRow {
            id: self.next_id,
            is_fixed: existing.is_some() && self.fixed.contains(&key.name),
            name: field(&key.name, tr!("automatic name")),
            columns: field(&key.columns.join(", "), tr!("columns")),
            target: field(&target, tr!("table")),
            target_columns: field(&key.target_columns.join(", "), tr!("its primary key")),
            rules: key.rules,
            existing,
        });
    }

    pub(super) fn add_check(&mut self, existing: Option<Check>, window: &mut Window, cx: &mut Context<Self>) {
        let check = existing.unwrap_or_default();
        self.next_id += 1;
        self.checks.push(CheckRow {
            id: self.next_id,
            name: Field::new(&check.name, tr!("automatic name"), window, cx),
            condition: Field::new(&check.condition, tr!("condition, such as: price > 0"), window, cx),
            options: check.options,
        });
    }

    pub(super) fn designed_index(&self, row: &IndexRow, cx: &App) -> Index {
        let old = row.existing.as_ref();
        if let Some(old) = old.filter(|_| row.is_fixed) {
            return old.clone();
        }
        let is_constraint = match row.kind {
            IndexKind::Plain => false,
            IndexKind::Unique => {
                !self.engine.has_unique_constraints() && old.is_some_and(|old| old.unique && old.constraint)
            }
            IndexKind::Constraint => true,
        };
        Index {
            name: row.name.text(cx),
            unique: row.kind != IndexKind::Plain,
            constraint: is_constraint,
            partial: old.is_some_and(|old| old.partial),
            columns: row.columns.list_or(old.map(|old| &old.columns), cx),
            details: IndexDetails {
                method: row.method.clone(),
                include: row.include.list_or(old.map(|old| &old.details.include), cx),
                filter: row.filter.text(cx),
                options: old.map(|old| old.details.options.clone()).unwrap_or_default(),
                comment: row.comment.text(cx),
            },
        }
    }

    pub(super) fn designed_key(&self, row: &KeyRow, cx: &App) -> ForeignKey {
        let old = row.existing.as_ref();
        if let Some(old) = old.filter(|_| row.is_fixed) {
            return old.clone();
        }
        let workspace = self.workspace.read(cx);
        let target = row.target.text(cx);
        let (target_schema, target_table) = match (old, target.split_once('.')) {
            (Some(old), _) if !row.target.is_changed(cx) => (old.target_schema.clone(), old.target_table.clone()),
            (_, Some((schema, table))) if workspace.table(self.source.id, &self.schema, &target).is_none() => {
                (schema.to_owned(), table.to_owned())
            }
            _ => (self.schema.clone(), target),
        };
        let mut target_columns = row.target_columns.list_or(old.map(|old| &old.target_columns), cx);
        let is_filled = old.is_some() && !row.target_columns.is_changed(cx);
        if target_columns.is_empty()
            && !is_filled
            && let Some(table) = workspace.table(self.source.id, &target_schema, &target_table)
        {
            // MySQL wants to see them.
            target_columns = table.columns.iter().filter(|c| c.primary_key).map(|c| c.name.clone()).collect();
        }
        ForeignKey {
            name: row.name.text(cx),
            columns: row.columns.list_or(old.map(|old| &old.columns), cx),
            target_schema,
            target_table,
            target_columns,
            rules: row.rules.clone(),
        }
    }

    pub(super) fn designed_check(&self, row: &CheckRow, cx: &App) -> Check {
        Check { name: row.name.text(cx), condition: row.condition.text(cx), options: row.options.clone() }
    }

    // ------------------------------------------------------------------------
    // Rows
    // ------------------------------------------------------------------------

    pub(super) fn index(&self, row: &IndexRow, index: usize, cx: &Context<Self>) -> Div {
        let (id, number) = (row.id, index + 1);
        let remove = remove_button(id, tr!("Remove Index"), cx, |form, id| form.indexes.retain(|row| row.id != id));
        let line = h_flex().gap(dp(6.));
        if let Some(index) = row.existing.as_ref().filter(|_| row.is_fixed) {
            let unique = if index.unique { "unique, " } else { "" };
            let details = format!("({unique}{})", index.columns.join(", "));
            return line.child(existing(&index.name, details, cx)).child(remove);
        }

        let engine = self.engine;
        let kinds = [IndexKind::Plain, IndexKind::Unique, IndexKind::Constraint];
        let kinds = kinds.into_iter().filter(|kind| *kind != IndexKind::Constraint || engine.has_unique_constraints());
        let form = cx.weak_entity();
        let kind = choice(
            tr!("Kind of Index {number}", number),
            kinds,
            row.kind,
            |kind| kind.label().into(),
            move |kind, _, cx| {
                let _ = form.update(cx, |form, cx| {
                    if let Some(row) = form.indexes.iter_mut().find(|row| row.id == id && row.kind != kind) {
                        // The methods of a key are others.
                        if [row.kind, kind].contains(&IndexKind::Constraint) {
                            row.method.clear();
                        }
                        row.kind = kind;
                        cx.notify();
                    }
                });
            },
        );
        let options = self.index_options(row, number, cx);
        let toggle = options.is_some().then(|| {
            let label = tr!("Options of Index {number}", number);
            let toggle = cx.listener(move |form: &mut Self, _: &gpui_kit::ClickEvent, _: &mut Window, cx| {
                if let Some(row) = form.indexes.iter_mut().find(|row| row.id == id) {
                    row.is_open = !row.is_open;
                    cx.notify();
                }
            });
            let button = toggle_button(IconName::SlidersHorizontal, tr!("Options"), row.is_open, cx);
            div().id(("options", id)).flex_none().child(button.accessibility_label(label).on_click(toggle))
        });
        let line = line
            .child(row.columns.view(tr!("Index Columns {number}", number), true))
            .child(row.name.view(tr!("Index Name {number}", number), true))
            .child(kind)
            .children(toggle)
            .child(remove);
        v_flex().gap(dp(6.)).child(line).children(options.filter(|_| row.is_open))
    }

    /// `None` if there is nothing more to choose.
    fn index_options(&self, row: &IndexRow, number: usize, cx: &Context<Self>) -> Option<Div> {
        let (engine, id) = (self.engine, row.id);
        let is_key = row.kind == IndexKind::Constraint;
        let mut parts = Vec::new();
        if !is_key && !engine.index_methods().is_empty() {
            let mut methods: Vec<SharedString> = vec!["".into()];
            methods.extend(engine.index_methods().iter().map(|method| SharedString::from(*method)));
            let current = SharedString::from(row.method.clone());
            if !methods.contains(&current) {
                methods.push(current.clone());
            }
            let form = cx.weak_entity();
            let label = move |method: SharedString| {
                if method.is_empty() { usual_method(engine).into() } else { method }
            };
            let method =
                choice(tr!("Type of Index {number}", number), methods, current, label, move |method, _, cx| {
                    let _ = form.update(cx, |form, cx| {
                        if let Some(row) = form.indexes.iter_mut().find(|row| row.id == id) {
                            row.method = method.to_string();
                            cx.notify();
                        }
                    });
                });
            parts.push(div().flex_none().child(method));
        }
        if engine.can_include_columns() && (!is_key || engine == Engine::Postgres) {
            parts.push(labeled("INCLUDE", row.include.view(tr!("Included Columns {number}", number), true), cx));
        }
        if engine.has_partial_indexes() && !is_key {
            parts.push(labeled("WHERE", row.filter.view(tr!("Index Condition {number}", number), true), cx));
        }
        if engine.has_index_comments() && !is_key {
            parts.push(labeled("COMMENT", row.comment.view(tr!("Index Comment {number}", number), true), cx));
        }
        (!parts.is_empty()).then(|| options_line().children(parts))
    }

    pub(super) fn key(&self, row: &KeyRow, index: usize, cx: &Context<Self>) -> Div {
        let (id, number) = (row.id, index + 1);
        let remove = remove_button(id, tr!("Remove Foreign Key"), cx, |form, id| form.keys.retain(|r| r.id != id));
        let line = h_flex().gap(dp(6.));
        if let Some(key) = row.existing.as_ref().filter(|_| row.is_fixed) {
            let (from, to) = (key.columns.join(", "), key.target_columns.join(", "));
            return line
                .child(existing(&key.name, format!("({from}) → {} ({to})", key.target_table), cx))
                .child(remove);
        }

        let catalog = self.workspace.read(cx).catalog(self.source.id);
        let schema = catalog.and_then(|catalog| catalog.schemas.iter().find(|s| s.name == self.schema));
        let tables = schema.into_iter().flat_map(|schema| &schema.tables).filter(|table| !table.kind.is_view());
        let tables: Vec<SharedString> = tables.take(MAX_CHOICES).map(|table| table.name.clone().into()).collect();
        let target = h_flex()
            .flex_1()
            .min_w_0()
            .gap(dp(2.))
            .child(row.target.view(tr!("Target Table {number}", number), true))
            .child(choices(("tables", id), tr!("Tables"), tables, &row.target.input));
        let line = line
            .child(row.columns.view(tr!("Key Columns {number}", number), true))
            .child(small_text(tr!("refers to"), palette(cx).text_muted))
            .child(target)
            .child(row.target_columns.view(tr!("Target Columns {number}", number), true))
            .child(remove);
        v_flex().gap(dp(6.)).child(line).child(self.key_options(row, number, cx))
    }

    fn key_options(&self, row: &KeyRow, number: usize, cx: &Context<Self>) -> Div {
        let id = row.id;
        let set = |set: fn(&mut KeyRules, Rule)| {
            let form = cx.weak_entity();
            move |rule: Rule, _: &mut Window, cx: &mut App| {
                let _ = form.update(cx, |form, cx| {
                    if let Some(row) = form.keys.iter_mut().find(|row| row.id == id) {
                        set(&mut row.rules, rule);
                        cx.notify();
                    }
                });
            }
        };
        let changes = || self.engine.on_changes().iter().copied().map(Rule::Change);
        let label = |rule: Rule| rule.sql().into();
        let rules = &row.rules;
        let on_delete = choice(format!("ON DELETE {number}"), changes(), Rule::Change(rules.on_delete), label, {
            set(|rules, rule| rule.change().into_iter().for_each(|change| rules.on_delete = change))
        });
        let on_update = choice(format!("ON UPDATE {number}"), changes(), Rule::Change(rules.on_update), label, {
            set(|rules, rule| rule.change().into_iter().for_each(|change| rules.on_update = change))
        });
        let deferral = self.engine.can_defer_keys().then(|| {
            let (options, current) = (Deferral::ALL.map(Rule::Deferral), Rule::Deferral(rules.deferral));
            let name = tr!("Time of the Check {number}", number);
            choice(name, options, current, label, {
                set(|rules, rule| {
                    if let Rule::Deferral(deferral) = rule {
                        rules.deferral = deferral;
                    }
                })
            })
        });
        let muted = palette(cx).text_muted;
        options_line()
            .child(row.name.view(tr!("Key Name {number}", number), true))
            .child(small_text("ON DELETE", muted))
            .child(on_delete)
            .child(small_text("ON UPDATE", muted))
            .child(on_update)
            .children(deferral)
    }

    pub(super) fn check(&self, row: &CheckRow, index: usize, cx: &Context<Self>) -> Div {
        let (id, number) = (row.id, index + 1);
        h_flex()
            .gap(dp(6.))
            .child(div().w(dp(240.)).flex_none().child(row.name.view(tr!("Check Name {number}", number), true)))
            .child(row.condition.view(tr!("Condition {number}", number), true))
            .child(remove_button(id, tr!("Remove Check"), cx, |form, id| form.checks.retain(|row| row.id != id)))
    }
}

/// One of the things to choose for a foreign key.
#[derive(Clone, Copy, PartialEq)]
enum Rule {
    Change(OnChange),
    Deferral(Deferral),
}

impl Rule {
    fn sql(self) -> &'static str {
        match self {
            Self::Change(change) => change.sql(),
            Self::Deferral(deferral) => deferral.sql(),
        }
    }

    fn change(self) -> Option<OnChange> {
        match self {
            Self::Change(change) => Some(change),
            Self::Deferral(_) => None,
        }
    }
}
