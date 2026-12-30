//! Asks where columns of a table lead to if the database does not know it.

use gpui_kit::{
    App, Context, Entity, Focusable as _, SharedString, Subscription, Window,
    component::{
        h_flex,
        input::{InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{Catalog, DbObject, ForeignKey, Schema, Table, code::named_after, template::split_list};
use uuid::Uuid;

use crate::{
    language::tr,
    source_dialog::row,
    table_dialog::{MAX_CHOICES, choices},
    theme::{TEXT, dp},
    virtual_dialog::{Form, open_form},
    widgets::text_field,
    workspace::Workspace,
};

/// A field that is filled in from the others, until the user types something else.
struct Field {
    input: Entity<InputState>,
    offer: String,
}

impl Field {
    fn offer(&mut self, text: String, window: &mut Window, cx: &mut App) {
        if *self.input.read(cx).value() == *self.offer && self.offer != text {
            self.input.update(cx, |input, cx| input.set_value(text.clone(), window, cx));
            self.offer = text;
        }
    }
}

pub struct KeyForm {
    workspace: Entity<Workspace>,
    source: Uuid,
    table: DbObject,
    columns: Field,
    target: Field,
    target_columns: Field,
    _typed: [Subscription; 3],
    _workspace_changed: Subscription,
}

impl KeyForm {
    /// Without columns, it starts with one that is named after another table. `on_ok` gets the key.
    pub fn open(
        source: Uuid,
        table: DbObject,
        columns: &[String],
        workspace: &Entity<Workspace>,
        on_ok: impl Fn(ForeignKey, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = tr!("Virtual Foreign Key of {table}", table = table.name);
        let dialog = cx.new(|cx| {
            let mut field = || Field { input: cx.new(|cx| InputState::new(window, cx)), offer: String::new() };
            let (columns, target, target_columns) = (field(), field(), field());
            let typed = [&columns, &target, &target_columns].map(|field| {
                cx.subscribe_in(&field.input, window, |dialog: &mut Self, _, event, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        dialog.fill_in(window, cx);
                    }
                })
            });
            // The columns of the other table can arrive after its name.
            let changed =
                cx.observe_in(workspace, window, |dialog: &mut Self, _, window, cx| dialog.fill_in(window, cx));
            Self {
                workspace: workspace.clone(),
                source,
                table,
                columns,
                target,
                target_columns,
                _typed: typed,
                _workspace_changed: changed,
            }
        });
        let first = dialog.update(cx, |dialog, cx| {
            let columns = if columns.is_empty() { dialog.likely_column(cx) } else { columns.join(", ") };
            dialog.columns.offer(columns, window, cx);
            dialog.fill_in(window, cx);
            let is_empty = dialog.columns.offer.is_empty();
            if is_empty { dialog.columns.input.clone() } else { dialog.target.input.clone() }
        });
        first.update(cx, |input, cx| input.set_selected_range(0..input.value().len(), cx));
        let focus = first.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));

        open_form(title, dp(480.), dialog, tr!("Add"), move |key, _, cx| on_ok(key, cx), window, cx);
    }

    fn catalog<'a>(&self, cx: &'a App) -> Option<&'a Catalog> {
        self.workspace.read(cx).catalog(self.source)
    }

    fn own<'a>(&self, cx: &'a App) -> Option<&'a Table> {
        self.workspace.read(cx).table(self.source, &self.table.schema, &self.table.name)
    }

    /// One that leads nowhere yet.
    fn likely_column(&self, cx: &App) -> String {
        let Some((catalog, table)) = self.catalog(cx).zip(self.own(cx)) else { return String::new() };
        let free =
            table.columns.iter().filter(|column| !table.relations().any(|key| key.columns.contains(&column.name)));
        let mut names = free.map(|column| &column.name);
        names.find(|name| named_after(catalog, &self.table.schema, table, name).is_some()).cloned().unwrap_or_default()
    }

    /// All tables, first those of the same schema, with the names that the user types for them.
    fn tables<'a>(&'a self, cx: &'a App) -> impl Iterator<Item = (String, &'a Schema, &'a Table)> {
        let is_own = |schema: &&Schema| schema.name == self.table.schema;
        let (own, others): (Vec<_>, Vec<_>) =
            self.catalog(cx).into_iter().flat_map(|catalog| &catalog.schemas).partition(is_own);
        own.into_iter()
            .chain(others)
            .flat_map(move |schema| schema.tables.iter().map(move |table| (self.name(schema, table), schema, table)))
    }

    fn name(&self, schema: &Schema, table: &Table) -> String {
        if schema.name == self.table.schema { table.name.clone() } else { format!("{}.{}", schema.name, table.name) }
    }

    fn found<'a>(&'a self, cx: &'a App) -> Option<(&'a Schema, &'a Table)> {
        let name = self.target.input.read(cx).value();
        self.tables(cx).find(|(known, ..)| *known == name.trim()).map(|(_, schema, table)| (schema, table))
    }

    fn fill_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = match &list(&self.columns, cx)[..] {
            [column] => self.catalog(cx).zip(self.own(cx)).and_then(|(catalog, table)| {
                let (schema, table) = named_after(catalog, &self.table.schema, table, column)?;
                Some(self.name(schema, table))
            }),
            _ => None,
        };
        self.target.offer(target.unwrap_or_default(), window, cx);
        if let Some((schema, table)) = self.found(cx) {
            let _ = self.workspace.read(cx).table(self.source, &schema.name, &table.name);
        }
        let keys = self.found(cx).map(|(_, table)| {
            let keys = table.columns.iter().filter(|column| column.primary_key);
            keys.map(|column| column.name.as_str()).collect::<Vec<_>>().join(", ")
        });
        self.target_columns.offer(keys.unwrap_or_default(), window, cx);
        cx.notify();
    }
}

impl Form for KeyForm {
    type Made = ForeignKey;

    fn made(&self, cx: &App) -> Result<ForeignKey, Option<String>> {
        let missing = |table: &Table, names: &[String]| {
            let has = |name: &String| table.columns.iter().any(|column| column.name == *name);
            let name = names.iter().find(|name| !has(name))?;
            Some(tr!("{table} has no column {name}.", table = table.name, name))
        };
        let own = self.own(cx).ok_or(None)?;
        let (columns, target_columns) = (list(&self.columns, cx), list(&self.target_columns, cx));
        if let Some(problem) = missing(own, &columns) {
            return Err(Some(problem));
        }
        let Some((schema, target)) = self.found(cx) else {
            let name = self.target.input.read(cx).value();
            return Err((!name.is_empty()).then(|| tr!("There is no table or view {name}.", name)));
        };
        if let Some(problem) = missing(target, &target_columns) {
            return Err(Some(problem));
        }
        if columns.is_empty() || target_columns.is_empty() {
            return Err(None);
        }
        if columns.len() != target_columns.len() {
            return Err(Some(tr!("Both sides need the same number of columns").into()));
        }
        let key = ForeignKey {
            name: format!("{}_{}_fk", own.name, columns.join("_")),
            columns,
            target_schema: schema.name.clone(),
            target_table: target.name.clone(),
            target_columns,
            ..ForeignKey::default()
        };
        match own.relations().any(|known| known.is_like(&key)) {
            true => Err(Some(tr!("This foreign key is there already").into())),
            false => Ok(key),
        }
    }
}

fn list(field: &Field, cx: &App) -> Vec<String> {
    split_list(&field.input.read(cx).value()).into_iter().map(str::to_owned).collect()
}

impl Render for KeyForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let columns_of = |table: Option<&Table>| -> Vec<SharedString> {
            table.into_iter().flat_map(|table| &table.columns).map(|column| column.name.clone().into()).collect()
        };
        let tables = self.tables(cx).take(MAX_CHOICES).map(|(name, ..)| name.into()).collect();
        let target_columns = columns_of(self.found(cx).map(|(_, table)| table));
        let fields = [
            ("columns", tr!("Columns"), &self.columns, columns_of(self.own(cx))),
            ("target", tr!("Target Table"), &self.target, tables),
            ("target columns", tr!("Target Columns"), &self.target_columns, target_columns),
        ];
        v_flex().text_size(TEXT).gap(dp(10.)).children(fields.map(|(id, label, field, options)| {
            let input = div().flex_1().min_w_0().child(text_field(&field.input).aria_label(label));
            row(label, h_flex().gap(dp(2.)).child(input).child(choices((id, 0), label, options, &field.input)))
        }))
    }
}
