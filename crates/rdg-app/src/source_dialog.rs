//! The data source properties, and the prompt for a missing password.

use egui::{Grid, TextEdit, Ui, vec2};
use rdg_db::{DataSource, Engine, Result, SourceColor, TlsMode};

use crate::{
    backend::{Backend, Job},
    icons, theme,
    theme::palette,
    widgets::{dialog, icon_label, primary_button, secondary_button},
};

const FIELD_WIDTH: f32 = 340.0;

pub struct SourceDialog {
    source: DataSource,
    is_new: bool,
    /// The name follows the other fields until the user types one.
    named: bool,
    port: String,
    /// `None` until the user types. An existing password is never shown.
    password: Option<String>,
    test: Test,
}

enum Test {
    None,
    Running(Job<Result<()>>),
    Done(Result<()>),
}

pub enum DialogResult {
    Open,
    Cancelled,
    Saved { source: DataSource, password: Option<String> },
}

impl SourceDialog {
    pub fn create(engine: Engine) -> Self {
        Self::new(DataSource::new(engine), true)
    }

    pub fn edit(source: DataSource) -> Self {
        Self::new(source, false)
    }

    /// Starts a new data source with the settings of another one. The password is
    /// not copied, as the copy usually points to another server.
    pub fn duplicate(source: &DataSource) -> Self {
        let mut copy = source.clone();
        copy.id = DataSource::new(source.engine).id;
        copy.name = format!("{} [2]", source.name);
        Self { named: true, ..Self::new(copy, true) }
    }

    fn new(source: DataSource, is_new: bool) -> Self {
        let port = source.port.to_string();
        Self { named: !is_new, source, is_new, port, password: None, test: Test::None }
    }

    pub fn show(&mut self, ui: &mut Ui, backend: &Backend) -> DialogResult {
        if let Test::Running(job) = &self.test
            && let Some(result) = job.poll()
        {
            self.test = Test::Done(result);
        }
        let title = if self.is_new { "New Data Source" } else { "Data Source Properties" };
        let before = (self.source.clone(), self.password.clone());
        let (result, dismissed) = dialog(ui, "data source", title, 480.0, |ui| {
            Grid::new("fields").num_columns(2).spacing(vec2(12.0, 8.0)).show(ui, |ui| self.fields(ui));
            self.test_result(ui);
            self.buttons(ui, backend)
        });
        // An old test says nothing about changed settings.
        if before != (self.source.clone(), self.password.clone()) {
            self.test = Test::None;
        }
        if dismissed { DialogResult::Cancelled } else { result }
    }

    fn fields(&mut self, ui: &mut Ui) {
        let source = &mut self.source;
        if !self.named {
            source.name = source.suggested_name();
        }
        self.named |= text_row(ui, "Name", &mut source.name, "");
        ui.label("Database type");
        let mut engine = source.engine;
        egui::ComboBox::from_id_salt("engine").selected_text(engine.label()).width(FIELD_WIDTH).show_ui(ui, |ui| {
            for option in Engine::ALL {
                ui.selectable_value(&mut engine, option, option.label());
            }
        });
        ui.end_row();
        if engine != source.engine {
            let fresh = DataSource::new(engine);
            (source.engine, source.host, source.port) = (engine, fresh.host, fresh.port);
            source.database.clear();
            self.port = source.port.to_string();
        }

        if source.engine.is_file() {
            ui.label("File");
            let right_to_left = egui::Layout::right_to_left(egui::Align::Center);
            ui.allocate_ui_with_layout(vec2(FIELD_WIDTH, theme::ROW_HEIGHT), right_to_left, |ui| {
                if ui.button("Browse…").clicked()
                    && let Some(path) = rfd::FileDialog::new().pick_file()
                {
                    source.database = path.to_string_lossy().into_owned();
                }
                let field = TextEdit::singleline(&mut source.database).hint_text("/path/to/database.sqlite");
                let field = ui.add(field.desired_width(ui.available_width()));
                field.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::TextInput, true, "File"));
            });
            ui.end_row();
        } else {
            text_row(ui, "Host", &mut source.host, "localhost");
            let default = source.engine.default_port();
            text_row(ui, "Port", &mut self.port, &default.to_string());
            self.port.retain(|c| c.is_ascii_digit());
            source.port = self.port.parse().unwrap_or(default);
            text_row(ui, "User", &mut source.user, "");

            ui.label("Password");
            let mut password = self.password.clone().unwrap_or_default();
            let hint = if self.is_new { "" } else { "<unchanged>" };
            let field = TextEdit::singleline(&mut password).password(true).hint_text(hint).desired_width(FIELD_WIDTH);
            if ui.add(field).changed() {
                self.password = Some(password);
            }
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut source.save_password, "Save the password in the system keychain");
            ui.end_row();

            text_row(ui, "Database", &mut source.database, "");
            ui.label("TLS");
            egui::ComboBox::from_id_salt("tls").selected_text(source.tls.label()).width(FIELD_WIDTH).show_ui(
                ui,
                |ui| {
                    for mode in TlsMode::ALL {
                        ui.selectable_value(&mut source.tls, mode, mode.label());
                    }
                },
            );
            ui.end_row();
        }

        ui.label("Color");
        ui.horizontal(|ui| {
            color_choice(ui, &mut source.color, None);
            for color in SourceColor::ALL {
                color_choice(ui, &mut source.color, Some(color));
            }
        });
        ui.end_row();
        ui.label("");
        ui.checkbox(&mut source.read_only, "Read-only");
        ui.end_row();
    }

    fn test_result(&self, ui: &mut Ui) {
        let colors = palette(ui);
        let (icon, text, color) = match &self.test {
            Test::None => return,
            Test::Running(_) => (icons::ARROWS_CLOCKWISE, "Connecting…", colors.text_muted),
            Test::Done(Ok(())) => (icons::CHECK, "Connection works", colors.success),
            Test::Done(Err(error)) => (icons::WARNING_CIRCLE, &*error.message, colors.danger),
        };
        ui.add_space(8.0);
        icon_label(ui, icon, text, color);
    }

    fn buttons(&mut self, ui: &mut Ui, backend: &Backend) -> DialogResult {
        let complete = if self.source.engine.is_file() {
            !self.source.database.trim().is_empty()
        } else {
            !self.source.host.trim().is_empty()
        };
        let mut result = DialogResult::Open;
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let testing = matches!(self.test, Test::Running(_));
            if secondary_button(ui, "Test Connection", complete && !testing).clicked() {
                self.test = Test::Running(backend.test(&self.source, self.password.clone()));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_button(ui, "OK", complete).clicked() {
                    let mut source = self.source.clone();
                    if source.name.trim().is_empty() {
                        source.name = source.suggested_name();
                    }
                    result = DialogResult::Saved { source, password: self.password.clone() };
                }
                if secondary_button(ui, "Cancel", true).clicked() {
                    result = DialogResult::Cancelled;
                }
            });
        });
        result
    }
}

/// A labelled text field. Returns whether the user changed it.
fn text_row(ui: &mut Ui, label: &str, text: &mut String, hint: &str) -> bool {
    ui.label(label);
    let response = ui.add(TextEdit::singleline(text).hint_text(hint).desired_width(FIELD_WIDTH));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::TextInput, true, label));
    ui.end_row();
    response.changed()
}

fn color_choice(ui: &mut Ui, chosen: &mut Option<SourceColor>, option: Option<SourceColor>) {
    let colors = palette(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(22.0, 22.0), egui::Sense::click());
    let label = option.map_or_else(|| "No color".to_owned(), |color| format!("{color:?}"));
    match option {
        Some(color) => _ = ui.painter().circle_filled(rect.center(), 7.0, theme::source_color(color)),
        None => _ = ui.painter().circle_stroke(rect.center(), 6.5, egui::Stroke::new(1.0, colors.text_faint)),
    }
    if *chosen == option {
        ui.painter().circle_stroke(rect.center(), 10.0, egui::Stroke::new(1.5, colors.accent));
    }
    if response.clicked() {
        *chosen = option;
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::accesskit::Role::RadioButton, true, *chosen == option, &label)
    });
    response.on_hover_text(label);
}

/// Asks for a password that is missing or was refused.
pub struct PasswordPrompt {
    pub source: DataSource,
    password: String,
    focus: bool,
}

impl PasswordPrompt {
    pub fn new(source: DataSource) -> Self {
        Self { source, password: String::new(), focus: true }
    }

    /// Returns `Some(None)` when cancelled.
    pub fn show(&mut self, ui: &mut Ui) -> Option<Option<String>> {
        let title = format!("Password for {}", self.source.name);
        let (result, dismissed) = dialog(ui, "password", &title, 360.0, |ui| {
            ui.weak(format!("{} on {}:{}", self.source.user, self.source.host, self.source.port));
            let field = TextEdit::singleline(&mut self.password).password(true).desired_width(f32::INFINITY);
            let response = ui.add(field);
            if std::mem::take(&mut self.focus) {
                response.request_focus();
            }
            let entered = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.checkbox(&mut self.source.save_password, "Save the password in the system keychain");
            crate::widgets::dialog_buttons(ui, |ui| {
                let ok = primary_button(ui, "OK", true).clicked() || entered;
                let cancel = secondary_button(ui, "Cancel", true).clicked();
                if ok { Some(Some(self.password.clone())) } else { cancel.then_some(None) }
            })
        });
        if dismissed { Some(None) } else { result }
    }
}
