//! The data editor: one table, page by page, with edits that are submitted together.

use egui::{Id, Key, Modifiers, TextEdit, Ui};
use rdg_db::{
    Column, ColumnInfo, DataSource, Engine, ErrorKind, ResultSet, Table, Value, Window, edit,
    edit::{RowChange, RowKey},
};

use crate::{
    action::{Action, counted},
    backend::{Backend, Command, Event, SessionHandle},
    console::PAGE_SIZE,
    grid::{Grid, GridAction, GridModel, RowState},
    icons,
    results::{PageMove, Target, choose_file, copy_as, copy_selection, export_menus, pager, value_panel},
    theme::{self, TOOLBAR_HEIGHT, palette},
    widgets::{
        dialog, dialog_buttons, hairline, icon_button, icon_label, primary_button, secondary_button,
        tinted_icon_button, toggle_button, toolbar, toolbar_separator,
    },
};

pub struct TableTab {
    pub source: DataSource,
    pub schema: String,
    pub table: String,
    /// The structure as last seen in the catalog.
    info: Table,
    id: Id,
    session: SessionHandle,
    /// New settings that wait until the running statement is done.
    next_source: Option<DataSource>,
    data: TableData,
    grid: Grid,
    /// What the user typed, and what the shown page was loaded with.
    filter: String,
    order: String,
    applied: (String, String),
    /// Set by clicking a header. Typing an ORDER BY by hand clears it.
    sort: Option<(String, bool)>,
    total: Option<String>,
    busy: bool,
    error: Option<String>,
    show_value: bool,
    preview: bool,
    /// Waits for the user to confirm that pending edits can go.
    discard: Option<Load>,
}

/// A page to load.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Load {
    offset: usize,
    filter: String,
    order: String,
}

struct EditRow {
    /// Position in the loaded page. `None` for a new row.
    loaded: Option<usize>,
    values: Vec<Value>,
    /// For a new row: cells that were filled in. The rest get their default.
    changed: Vec<bool>,
    deleted: bool,
}

#[derive(Default)]
struct TableData {
    result: ResultSet,
    /// Catalog information for each column of the result.
    info: Vec<ColumnInfo>,
    rows: Vec<EditRow>,
    editable: bool,
    sort: Option<(String, bool)>,
}

impl GridModel for TableData {
    fn columns(&self) -> &[Column] {
        &self.result.columns
    }
    fn row_count(&self) -> usize {
        self.rows.len()
    }
    fn value(&self, row: usize, column: usize) -> &Value {
        &self.rows[row].values[column]
    }
    fn row_label(&self, row: usize) -> String {
        self.rows[row].loaded.map_or_else(|| "*".into(), |loaded| (self.result.offset + loaded + 1).to_string())
    }
    fn sorted(&self, column: usize) -> Option<bool> {
        let name = &self.result.columns[column].name;
        self.sort.as_ref().filter(|(sorted, _)| sorted == name).map(|(_, ascending)| *ascending)
    }
    fn row_state(&self, row: usize) -> RowState {
        match &self.rows[row] {
            EditRow { deleted: true, .. } => RowState::Deleted,
            EditRow { loaded: None, .. } => RowState::Inserted,
            _ => RowState::Unchanged,
        }
    }
    fn is_modified(&self, row: usize, column: usize) -> bool {
        self.rows[row].changed[column]
    }
    fn is_default(&self, row: usize, column: usize) -> bool {
        self.rows[row].loaded.is_none() && !self.rows[row].changed[column]
    }
    fn is_editable(&self, column: usize) -> bool {
        self.editable && !self.info[column].generated
    }
    fn is_key(&self, column: usize) -> bool {
        self.info[column].primary_key
    }
}

impl TableData {
    fn new(result: ResultSet, table: &Table, editable: bool, sort: Option<(String, bool)>) -> Self {
        let info = result
            .columns
            .iter()
            .map(|column| {
                // A column added since the last refresh is not in the catalog yet.
                table.columns.iter().find(|c| c.name == column.name).cloned().unwrap_or_else(|| ColumnInfo {
                    name: column.name.clone(),
                    type_name: column.type_name.clone(),
                    not_null: false,
                    primary_key: false,
                    generated: false,
                    default: None,
                    comment: None,
                })
            })
            .collect();
        let mut data = Self { result, info, rows: Vec::new(), editable, sort };
        data.revert();
        data
    }

    /// Shows the rows as they were loaded.
    fn revert(&mut self) {
        let rows = self.result.rows.iter().enumerate();
        self.rows = rows
            .map(|(index, values)| EditRow {
                loaded: Some(index),
                changed: vec![false; values.len()],
                values: values.clone(),
                deleted: false,
            })
            .collect();
    }

    fn set(&mut self, row: usize, column: usize, value: Value) {
        let edited = &mut self.rows[row];
        // Typing the old value back removes the mark.
        edited.changed[column] = edited.loaded.is_none_or(|loaded| self.result.rows[loaded][column] != value);
        edited.values[column] = value;
    }

    fn add_row(&mut self) -> usize {
        let count = self.result.columns.len();
        self.rows.push(EditRow {
            loaded: None,
            values: vec![Value::Null; count],
            changed: vec![false; count],
            deleted: false,
        });
        self.rows.len() - 1
    }

    /// Marks saved rows as deleted, and removes new ones right away.
    fn delete(&mut self, rows: std::ops::RangeInclusive<usize>) {
        for row in rows.rev() {
            if self.rows[row].loaded.is_some() {
                self.rows[row].deleted = true;
            } else {
                self.rows.remove(row);
            }
        }
    }

    /// Deletes come first and inserts last, so that a deleted key can be used again.
    fn changes(&self) -> Vec<RowChange> {
        let key = |row: &EditRow| row.loaded.map(|loaded| RowKey::new(&self.info, &self.result.rows[loaded]));
        let edited = |row: &EditRow| -> Vec<(String, Value)> {
            let cells = self.info.iter().zip(&row.values).zip(&row.changed);
            cells.filter(|(_, changed)| **changed).map(|((i, v), _)| (i.name.clone(), v.clone())).collect()
        };
        let (mut deletes, mut updates, mut inserts) = (Vec::new(), Vec::new(), Vec::new());
        for row in &self.rows {
            match key(row) {
                Some(key) if row.deleted => deletes.push(RowChange::Delete { key }),
                Some(key) if row.changed.contains(&true) => updates.push(RowChange::Update { key, set: edited(row) }),
                Some(_) => {}
                None => inserts.push(RowChange::Insert { values: edited(row) }),
            }
        }
        deletes.into_iter().chain(updates).chain(inserts).collect()
    }
}

impl TableTab {
    pub fn open(backend: &Backend, source: &DataSource, schema: &str, table: &Table) -> Self {
        let mut tab = Self {
            source: source.clone(),
            schema: schema.to_owned(),
            table: table.name.clone(),
            info: table.clone(),
            id: Id::unique(("table", source.id, schema, &table.name)),
            session: backend.session(source),
            next_source: None,
            data: TableData::default(),
            grid: Grid::default(),
            filter: String::new(),
            order: String::new(),
            applied: Default::default(),
            sort: None,
            total: None,
            busy: false,
            error: None,
            show_value: false,
            preview: false,
            discard: None,
        };
        tab.load(Load { offset: 0, filter: String::new(), order: String::new() });
        tab
    }

    pub fn unsaved(&self) -> Option<String> {
        let count = self.data.changes().len();
        (count > 0).then(|| format!("{}: {} not submitted.", self.table, counted(count, "change")))
    }

    fn is_editable(&self) -> bool {
        !self.info.kind.is_view() && !self.source.read_only
    }

    fn engine(&self) -> Engine {
        self.source.engine
    }

    /// Loads a page, after asking if that would throw away edits.
    fn request(&mut self, load: Load) {
        if self.data.changes().is_empty() {
            self.load(load);
        } else {
            self.discard = Some(load);
        }
    }

    fn load(&mut self, load: Load) {
        if self.applied.0 != load.filter {
            self.total = None;
        }
        let sql = edit::table_query(self.engine(), &self.schema, &self.table, &load.filter, &load.order);
        self.applied = (load.filter, load.order);
        self.busy = true;
        self.error = None;
        let window = Window { offset: load.offset, limit: Some(PAGE_SIZE) };
        self.session.send(Command::Run { statements: vec![sql], window });
    }

    /// The current page with the filter and order that are in the fields now.
    fn page(&self, offset: usize) -> Load {
        Load { offset, filter: self.filter.clone(), order: self.order.clone() }
    }

    fn statements(&self) -> Vec<String> {
        self.data.changes().iter().map(|c| c.to_sql(self.engine(), &self.schema, &self.table)).collect()
    }

    fn submit(&mut self) {
        let statements = self.statements();
        if !statements.is_empty() && !self.busy {
            self.busy = true;
            self.error = None;
            self.session.send(Command::Apply(statements));
        }
    }

    pub fn update_source(&mut self, source: &DataSource) {
        self.next_source = Some(source.clone());
    }

    /// `table` is the newest structure, if the catalog still has this table.
    pub fn poll(&mut self, backend: &Backend, table: Option<&Table>, actions: &mut Vec<Action>) {
        if let Some(table) = table.filter(|t| **t != self.info) {
            self.info = table.clone();
        }
        if !self.busy
            && let Some(source) = self.next_source.take()
        {
            self.session = backend.session(&source);
            self.source = source;
            self.data.editable = self.is_editable();
        }
        while let Some(event) = self.session.poll() {
            match event {
                Event::Finished(execution) => match execution.result {
                    Ok((results, _)) => {
                        let Some(result) = results.into_iter().next() else { continue };
                        if self.data.result.columns != result.columns {
                            self.grid.reset();
                        }
                        self.grid.clear_selection();
                        self.data = TableData::new(result, &self.info, self.is_editable(), self.sort.clone());
                    }
                    Err(error) => {
                        if error.kind == ErrorKind::Auth {
                            actions.push(Action::AskPassword(self.source.id));
                        }
                        self.error = Some(error.message);
                    }
                },
                Event::RunDone => self.busy = false,
                Event::Applied(Ok(())) => {
                    actions.push(Action::info(format!("Changes to {} submitted", self.table)));
                    self.total = None;
                    self.data.rows.clear();
                    self.load(self.page(self.data.result.offset));
                }
                Event::Applied(Err(error)) => {
                    self.busy = false;
                    self.error = Some(error.message);
                }
                Event::Counted(result) => {
                    self.busy = false;
                    match result {
                        Ok(total) => self.total = Some(total),
                        Err(error) => self.error = Some(error.message),
                    }
                }
                Event::Exported(result) => {
                    self.busy = false;
                    actions.push(match result {
                        Ok((path, rows)) => {
                            Action::info(format!("{} exported to {}", counted(rows, "row"), path.display()))
                        }
                        Err(error) => Action::error(error.message),
                    });
                }
                Event::Started { .. } | Event::Transaction { .. } => {}
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
            self.submit();
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::R)) {
            self.request(self.page(self.data.result.offset));
        }
        toolbar(ui, TOOLBAR_HEIGHT, |ui| self.controls(ui, actions));
        hairline(ui);
        toolbar(ui, 30.0, |ui| self.filter_bar(ui));
        hairline(ui);
        if let Some(error) = &self.error {
            let colors = palette(ui);
            egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
                icon_label(ui, icons::WARNING_CIRCLE, error, colors.danger);
            });
            hairline(ui);
        }

        if self.show_value {
            let current = self.grid.current();
            let cell = current.map(|(row, column)| (&self.data.result.columns[column], self.data.value(row, column)));
            let editable = current.is_some_and(|(_, column)| self.data.is_editable(column));
            let edited = value_panel(ui, self.id, cell, editable);
            if let (Some((row, column)), Some(text)) = (current, edited) {
                self.edit(row, column, &text);
            }
        }
        for action in self.grid.show(ui, self.id, &self.data) {
            self.handle(action, actions);
        }
        self.show_preview(ui);
        self.show_discard(ui);
    }

    fn edit(&mut self, row: usize, column: usize, text: &str) {
        let value = Value::parse(text, self.data.result.columns[column].kind);
        self.data.set(row, column, value);
    }

    fn handle(&mut self, action: GridAction, actions: &mut Vec<Action>) {
        match action {
            GridAction::Edit { row, column, text } => self.edit(row, column, &text),
            GridAction::Copy => actions.extend(copy_selection(&self.grid, &self.data)),
            GridAction::SetNull => {
                let cells = self.grid.selected_rows().zip(self.grid.selected_columns());
                for (row, column) in
                    cells.into_iter().flat_map(|(r, c)| r.flat_map(move |r| c.clone().map(move |c| (r, c))))
                {
                    if self.data.is_editable(column) {
                        self.data.set(row, column, Value::Null);
                    }
                }
            }
            GridAction::DeleteRows => self.delete_rows(),
            GridAction::Sort { column } => {
                let name = self.data.result.columns[column].name.clone();
                self.sort = match self.data.sorted(column) {
                    None => Some((name, true)),
                    Some(true) => Some((name, false)),
                    Some(false) => None,
                };
                self.order = self.sort.as_ref().map_or_else(String::new, |(name, ascending)| {
                    format!("{}{}", edit::quote(self.engine(), name), if *ascending { "" } else { " DESC" })
                });
                self.request(self.page(0));
            }
        }
    }

    fn delete_rows(&mut self) {
        if let Some(rows) = self.grid.selected_rows() {
            self.data.delete(rows);
        }
    }

    fn controls(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let colors = palette(ui);
        let mut count = false;
        if let Some(movement) = pager(ui, &self.data.result, self.total.as_deref(), !self.busy, &mut count) {
            let offset = self.data.result.offset;
            let offset = match movement {
                PageMove::First => 0,
                PageMove::Previous => offset.saturating_sub(PAGE_SIZE),
                PageMove::Next => offset + PAGE_SIZE,
                PageMove::Reload => offset,
            };
            self.request(self.page(offset));
        }
        if count && !self.busy {
            self.busy = true;
            let sql = edit::count_query(self.engine(), &self.schema, &self.table, &self.applied.0);
            self.session.send(Command::Count(sql));
        }
        toolbar_separator(ui);

        let editable = self.data.editable && !self.busy;
        if icon_button(ui, icons::PLUS, "Add Row", editable).clicked() {
            let row = self.data.add_row();
            let column = self.data.info.iter().position(|c| !c.primary_key).unwrap_or(0);
            self.grid.select(row, column);
        }
        if icon_button(ui, icons::MINUS, "Delete Rows", editable && self.grid.current().is_some()).clicked() {
            self.delete_rows();
        }
        let changed = editable && !self.data.changes().is_empty();
        if icon_button(ui, icons::ARROW_COUNTER_CLOCKWISE, "Revert Changes", changed).clicked() {
            self.data.revert();
            self.grid.clear_selection();
        }
        if icon_button(ui, icons::CODE, "Preview Pending Changes", changed).clicked() {
            self.preview = true;
        }
        if tinted_icon_button(ui, icons::UPLOAD_SIMPLE, "Submit", changed, false, colors.success).clicked() {
            self.submit();
        }
        toolbar_separator(ui);

        if let Some((format, target)) = export_menus(ui) {
            match target {
                Target::Clipboard => copy_as(&self.data.result, format, self.engine(), &self.table, actions),
                Target::File => {
                    if let Some(path) = choose_file(&self.table, format) {
                        let (filter, order) = &self.applied;
                        let sql = edit::table_query(self.engine(), &self.schema, &self.table, filter, order);
                        let table = rdg_db::complete::identifier(self.engine(), &self.table);
                        self.busy = true;
                        self.session.send(Command::Export { sql, table, format, path });
                    }
                }
            }
        }
        if self.busy {
            ui.add(egui::Spinner::new().size(14.0).color(colors.text_muted));
            if tinted_icon_button(ui, icons::STOP, "Cancel", true, false, colors.danger).clicked() {
                self.session.cancel();
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if toggle_button(ui, icons::SIDEBAR_SIMPLE, "Show Value Panel", self.show_value).clicked() {
                self.show_value = !self.show_value;
            }
            if self.source.read_only {
                let lock = egui::RichText::new(icons::LOCK_SIMPLE).font(theme::icon(15.0)).color(colors.warning);
                ui.label(lock).on_hover_text("Read-only");
            }
        });
    }

    /// `WHERE` and `ORDER BY`, written as SQL and applied with Enter.
    fn filter_bar(&mut self, ui: &mut Ui) {
        let colors = palette(ui);
        let width = ui.available_width() / 2.0 - 90.0;
        let mut apply = false;
        for (name, hint, text) in [
            ("WHERE", "id > 100 AND status = 'new'", &mut self.filter),
            ("ORDER BY", "created_at DESC", &mut self.order),
        ] {
            ui.label(egui::RichText::new(name).font(theme::code()).color(colors.keyword));
            ui.add_space(4.0);
            let field = TextEdit::singleline(text)
                .id(self.id.with(name))
                .font(theme::code())
                .frame(egui::Frame::NONE)
                .align(egui::Align2::LEFT_CENTER)
                .hint_text(egui::RichText::new(hint).font(theme::code()).color(colors.text_faint))
                .desired_width(width.max(80.0));
            let response = ui.add(field);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::TextInput, true, name));
            if response.changed() && name == "ORDER BY" {
                self.sort = None;
            }
            apply |= response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        }
        if apply {
            self.request(self.page(0));
        }
    }

    fn show_preview(&mut self, ui: &mut Ui) {
        if !self.preview {
            return;
        }
        let mut sql = self.statements().join(";\n") + ";";
        let (choice, dismissed) = dialog(ui, "preview", "Preview Pending Changes", 640.0, |ui| {
            egui::ScrollArea::both().max_height(360.0).show(ui, |ui| {
                let edit = TextEdit::multiline(&mut sql).font(theme::code()).interactive(false);
                ui.add(edit.desired_width(f32::INFINITY));
            });
            dialog_buttons(ui, |ui| {
                let submit = primary_button(ui, "Submit", true).clicked();
                let cancel = secondary_button(ui, "Cancel", true).clicked();
                if submit { Some(true) } else { cancel.then_some(false) }
            })
        });
        if choice.is_some() || dismissed {
            self.preview = false;
        }
        if choice == Some(true) {
            self.submit();
        }
    }

    fn show_discard(&mut self, ui: &mut Ui) {
        let Some(load) = &self.discard else { return };
        let count = self.data.changes().len();
        let (choice, dismissed) = dialog(ui, "discard", "Discard Changes?", 380.0, |ui| {
            ui.label(format!("{} not submitted. Loading new data discards all changes.", counted(count, "change")));
            dialog_buttons(ui, |ui| {
                let discard = primary_button(ui, "Discard", true).clicked();
                let cancel = secondary_button(ui, "Cancel", true).clicked();
                if discard { Some(true) } else { cancel.then_some(false) }
            })
        });
        if choice == Some(true) {
            let load = load.clone();
            self.discard = None;
            self.load(load);
        } else if choice == Some(false) || dismissed {
            self.discard = None;
        }
    }
}
