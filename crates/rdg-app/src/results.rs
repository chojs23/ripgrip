//! Read-only query results, and the controls they share with table data.

use std::{cmp::Ordering, path::PathBuf};

use egui::{Id, TextEdit, Ui, vec2};
use rdg_db::{Column, Engine, ResultSet, Value, ValueKind, export, export::Format};

use crate::{
    action::{Action, counted},
    grid::{Grid, GridAction, GridModel},
    icons,
    theme::{self, TOOLBAR_HEIGHT, palette},
    widgets::{icon_button, toggle_button, toolbar, toolbar_separator},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageMove {
    First,
    Previous,
    Next,
    Reload,
}

/// One result set of a console.
pub struct ResultView {
    pub title: String,
    pub sql: String,
    /// The statement only reads, so it may run again to get another page or to
    /// export every row. Running an `INSERT ... RETURNING` again would add rows.
    pub repeatable: bool,
    rows: LocalRows,
    grid: Grid,
    show_value: bool,
}

/// The loaded rows, sorted and filtered in memory.
struct LocalRows {
    result: ResultSet,
    /// Positions in `result.rows`, in display order.
    visible: Vec<usize>,
    sort: Option<(usize, bool)>,
    filter: String,
}

impl LocalRows {
    fn refresh(&mut self) {
        let filter = self.filter.to_lowercase();
        let rows = &self.result.rows;
        self.visible = (0..rows.len())
            .filter(|&row| {
                filter.is_empty()
                    || rows[row].iter().any(|v| v.display().is_some_and(|text| text.to_lowercase().contains(&filter)))
            })
            .collect();
        if let Some((column, ascending)) = self.sort {
            self.visible.sort_by(|&a, &b| {
                let order = compare(&rows[a][column], &rows[b][column]);
                if ascending { order } else { order.reverse() }
            });
        }
    }
}

fn compare(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Null, Value::Null) => Ordering::Equal,
        (Value::Null, _) => Ordering::Less,
        (_, Value::Null) => Ordering::Greater,
        (Value::Number(a), Value::Number(b)) => {
            let number = |text: &str| text.parse::<f64>().unwrap_or(f64::NAN);
            number(a).total_cmp(&number(b))
        }
        _ => a.display().cmp(&b.display()),
    }
}

impl GridModel for LocalRows {
    fn columns(&self) -> &[Column] {
        &self.result.columns
    }
    fn row_count(&self) -> usize {
        self.visible.len()
    }
    fn value(&self, row: usize, column: usize) -> &Value {
        &self.result.rows[self.visible[row]][column]
    }
    fn row_label(&self, row: usize) -> String {
        (self.result.offset + self.visible[row] + 1).to_string()
    }
    fn sorted(&self, column: usize) -> Option<bool> {
        self.sort.filter(|(c, _)| *c == column).map(|(_, ascending)| ascending)
    }
}

pub enum ResultRequest {
    Page(PageMove),
    /// Runs the query again and writes every row to the file.
    ExportAll {
        format: Format,
        path: PathBuf,
    },
}

impl ResultView {
    pub fn new(title: String, sql: String, repeatable: bool, result: ResultSet) -> Self {
        let mut view = Self {
            title,
            sql,
            repeatable,
            rows: LocalRows { result: ResultSet::default(), visible: Vec::new(), sort: None, filter: String::new() },
            grid: Grid::default(),
            show_value: false,
        };
        view.replace(result);
        view
    }

    /// Shows another page of the same query.
    pub fn replace(&mut self, result: ResultSet) {
        if self.rows.result.columns != result.columns {
            self.grid.reset();
            self.rows.sort = None;
        }
        self.grid.clear_selection();
        self.rows.result = result;
        self.rows.refresh();
    }

    pub fn offset(&self) -> usize {
        self.rows.result.offset
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        id: Id,
        engine: Engine,
        table: &str,
        busy: bool,
        actions: &mut Vec<Action>,
    ) -> Option<ResultRequest> {
        let mut request = None;
        toolbar(ui, TOOLBAR_HEIGHT, |ui| {
            let result = &self.rows.result;
            let movement = pager(ui, result, None, self.repeatable && !busy, &mut false);
            request = movement.map(ResultRequest::Page);
            toolbar_separator(ui);
            if let Some((format, target)) = export_menus(ui) {
                match target {
                    Target::Clipboard => copy_as(&self.rows.result, format, engine, table, actions),
                    Target::File if self.repeatable => {
                        request = choose_file(table, format).map(|path| ResultRequest::ExportAll { format, path });
                    }
                    Target::File => {
                        if let Some(path) = choose_file(table, format) {
                            actions.push(save_loaded(&self.rows.result, format, engine, table, &path));
                        }
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if toggle_button(ui, icons::SIDEBAR_SIMPLE, "Show Value Panel", self.show_value).clicked() {
                    self.show_value = !self.show_value;
                }
                let field = TextEdit::singleline(&mut self.rows.filter)
                    .hint_text("Filter loaded rows")
                    .desired_width(180.0)
                    .id(id.with("filter"));
                if ui.add(field).changed() {
                    self.grid.clear_selection();
                    self.rows.refresh();
                }
            });
        });
        crate::widgets::hairline(ui);

        if self.show_value {
            let cell = self
                .grid
                .current()
                .map(|(row, column)| (&self.rows.result.columns[column], self.rows.value(row, column)));
            value_panel(ui, id, cell, false);
        }
        for action in self.grid.show(ui, id, &self.rows) {
            match action {
                GridAction::Sort { column } => {
                    self.rows.sort = match self.rows.sort {
                        Some((c, true)) if c == column => Some((c, false)),
                        Some((c, false)) if c == column => None,
                        _ => Some((column, true)),
                    };
                    self.rows.refresh();
                }
                GridAction::Copy => actions.extend(copy_selection(&self.grid, &self.rows)),
                GridAction::Edit { .. } | GridAction::SetNull | GridAction::DeleteRows => {}
            }
        }
        request
    }
}

/// Page buttons and the `1-500 of 1234` label. Clicking the label counts all rows.
pub fn pager(
    ui: &mut Ui,
    result: &ResultSet,
    total: Option<&str>,
    enabled: bool,
    count: &mut bool,
) -> Option<PageMove> {
    let mut movement = None;
    let (offset, rows) = (result.offset, result.rows.len());
    if icon_button(ui, icons::CARET_LINE_LEFT, "First Page", enabled && offset > 0).clicked() {
        movement = Some(PageMove::First);
    }
    if icon_button(ui, icons::CARET_LEFT, "Previous Page", enabled && offset > 0).clicked() {
        movement = Some(PageMove::Previous);
    }
    let of = match total {
        Some(total) => format!(" of {total}"),
        None if result.has_more => format!(" of {}+", offset + rows),
        None => format!(" of {}", offset + rows),
    };
    let label = if rows == 0 { "0 rows".to_owned() } else { format!("{}-{}{of}", offset + 1, offset + rows) };
    let label = egui::RichText::new(label).font(theme::small());
    if ui.add(egui::Button::new(label).frame(false)).clicked() {
        *count = true;
    }
    if icon_button(ui, icons::CARET_RIGHT, "Next Page", enabled && result.has_more).clicked() {
        movement = Some(PageMove::Next);
    }
    if icon_button(ui, icons::ARROWS_CLOCKWISE, "Reload Page", enabled).clicked() {
        movement = Some(PageMove::Reload);
    }
    movement
}

pub enum Target {
    Clipboard,
    File,
}

/// The "Copy as" and "Export" menus.
pub fn export_menus(ui: &mut Ui) -> Option<(Format, Target)> {
    let mut chosen = None;
    for (icon, title, clipboard) in [(icons::COPY, "Copy Page As", true), (icons::EXPORT, "Export All Rows", false)] {
        let button = icon_button(ui, icon, title, true);
        egui::Popup::menu(&button).show(|ui| {
            ui.set_min_width(160.0);
            ui.label(egui::RichText::new(title).font(theme::small()).color(palette(ui).text_muted));
            for format in Format::ALL {
                if ui.button(format.label()).clicked() {
                    chosen = Some((format, if clipboard { Target::Clipboard } else { Target::File }));
                }
            }
        });
    }
    chosen
}

pub fn choose_file(table: &str, format: Format) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_file_name(format!("{table}.{}", format.extension()))
        .add_filter(format.label(), &[format.extension()])
        .save_file()
}

pub fn copy_as(result: &ResultSet, format: Format, engine: Engine, table: &str, actions: &mut Vec<Action>) {
    match export::to_string(result, format, engine, &rdg_db::complete::identifier(engine, table)) {
        Ok(text) => {
            actions.push(Action::Copy(text));
            actions.push(Action::info(format!("{} copied as {}", counted(result.rows.len(), "row"), format.label())));
        }
        Err(error) => actions.push(Action::error(error.message)),
    }
}

fn save_loaded(result: &ResultSet, format: Format, engine: Engine, table: &str, path: &PathBuf) -> Action {
    let text = export::to_string(result, format, engine, &rdg_db::complete::identifier(engine, table));
    match text.and_then(|text| Ok(std::fs::write(path, text)?)) {
        Ok(()) => Action::info(format!("{} saved to {}", counted(result.rows.len(), "row"), path.display())),
        Err(error) => Action::error(error.message),
    }
}

/// The selected cells, with tabs and newlines between them, as spreadsheets expect.
pub fn copy_selection(grid: &Grid, model: &dyn GridModel) -> Option<Action> {
    let (rows, columns) = (grid.selected_rows()?, grid.selected_columns()?);
    let lines: Vec<String> = rows
        .map(|row| {
            let cells: Vec<String> =
                columns.clone().map(|column| model.value(row, column).display().unwrap_or_default()).collect();
            cells.join("\t")
        })
        .collect();
    Some(Action::Copy(lines.join("\n")))
}

/// Shows the selected cell in full at the right. Returns the text once edited.
pub fn value_panel(ui: &mut Ui, id: Id, cell: Option<(&Column, &Value)>, editable: bool) -> Option<String> {
    let colors = palette(ui);
    let frame = egui::Frame::new().fill(colors.island).inner_margin(egui::Margin::same(8));
    egui::Panel::right(id.with("value"))
        .resizable(true)
        .default_size(280.0)
        .frame(frame)
        .show(ui, |ui| {
            let Some((column, value)) = cell else {
                ui.weak("Select a cell to see its value");
                return None;
            };
            let title = format!("{}  {}", column.name, column.type_name);
            ui.label(egui::RichText::new(title).font(theme::small()).color(colors.text_muted));
            ui.add_space(6.0);
            let mut text = value.display().unwrap_or_default();
            if !editable && column.kind == ValueKind::Json {
                text = pretty_json(&text).unwrap_or(text);
            }
            let hint = if *value == Value::Null { "<null>" } else { "" };
            let size = ui.available_size();
            let edited = egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| {
                    let edit = TextEdit::multiline(&mut text).font(theme::code()).interactive(editable).hint_text(hint);
                    ui.add_sized(vec2(size.x, size.y - 4.0), edit).changed()
                })
                .inner;
            edited.then_some(text)
        })
        .inner
}

fn pretty_json(text: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(text).ok().and_then(|v| serde_json::to_string_pretty(&v).ok())
}
