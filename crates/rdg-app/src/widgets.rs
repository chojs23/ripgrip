//! Small controls shared by every panel.

use egui::{
    Align2, Color32, CornerRadius, Frame, Key, Margin, Modal, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
    WidgetInfo, accesskit::Role, pos2, vec2,
};

use crate::theme::{self, ISLAND_RADIUS, palette};

/// A rounded content panel on the window frame. Fills the space that is left.
pub fn island<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let rect = ui.available_rect_before_wrap();
    let colors = palette(ui);
    let radius = CornerRadius::same(ISLAND_RADIUS);
    ui.painter().rect_filled(rect, radius, colors.island);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing.y = 0.0;
    let result = contents(&mut child);
    // The contents are clipped to a rectangle. This ring covers the corners that
    // stick out of the rounded shape. It needs (√2 - 1) × radius of width.
    let ring = Stroke::new(ISLAND_RADIUS as f32 * 0.45, colors.frame);
    ui.painter().rect_stroke(rect, radius, ring, StrokeKind::Outside);
    ui.allocate_rect(rect, Sense::hover());
    result
}

/// A toolbar button: only an icon, with no background until the pointer is on it.
pub fn icon_button(ui: &mut Ui, icon: &str, label: &str, enabled: bool) -> Response {
    tinted_icon_button(ui, icon, label, enabled, false, palette(ui).text)
}

pub fn toggle_button(ui: &mut Ui, icon: &str, label: &str, on: bool) -> Response {
    tinted_icon_button(ui, icon, label, true, on, palette(ui).text)
}

pub fn tinted_icon_button(ui: &mut Ui, icon: &str, label: &str, enabled: bool, on: bool, tint: Color32) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(26.0), sense);
    let colors = palette(ui);
    if on {
        ui.painter().rect_filled(rect, 6.0, colors.selected);
    } else if enabled && response.hovered() {
        ui.painter().rect_filled(rect, 6.0, colors.hover);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(rect, 6.0, Stroke::new(2.0, colors.accent), StrokeKind::Inside);
    }
    let color = if enabled { tint } else { colors.text_faint };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon, theme::icon(16.0), color);
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, on, label));
    response.on_hover_text(label)
}

/// An icon and a message next to it.
pub fn icon_label(ui: &mut Ui, icon: &str, text: &str, color: Color32) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(egui::RichText::new(icon).font(theme::icon(15.0)).color(color));
        ui.add(egui::Label::new(egui::RichText::new(text).color(color)).wrap());
    });
}

/// The blue button that does what a dialog is for.
pub fn primary_button(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    let text = egui::RichText::new(label).color(Color32::WHITE);
    let button = egui::Button::new(text).fill(palette(ui).accent).stroke(Stroke::NONE).min_size(vec2(72.0, 28.0));
    ui.add_enabled(enabled, button)
}

pub fn secondary_button(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    ui.add_enabled(enabled, egui::Button::new(label).min_size(vec2(72.0, 28.0)))
}

/// A hairline between toolbar groups.
pub fn toolbar_separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(5.0, 20.0), Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, palette(ui).control_edge));
}

/// A fixed-height row with its content centred vertically.
pub fn toolbar<R>(ui: &mut Ui, height: f32, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let inner = rect.shrink2(vec2(8.0, 0.0));
    let mut child =
        ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)));
    child.spacing_mut().item_spacing.x = 4.0;
    contents(&mut child)
}

pub fn hairline(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, palette(ui).border));
}

pub struct TabResponse {
    pub clicked: bool,
    pub closed: bool,
}

/// One tab of an editor or result area. `close` adds the close button.
pub fn tab(ui: &mut Ui, icon: &str, tint: Color32, title: &str, selected: bool, close: bool) -> TabResponse {
    let colors = palette(ui);
    let text_color = if selected { colors.text } else { colors.text_muted };
    let galley = ui.painter().layout_no_wrap(title.to_owned(), theme::body(), text_color);
    let icon_width = if icon.is_empty() { 0.0 } else { 22.0 };
    let close_width = if close { 22.0 } else { 0.0 };
    let size = vec2(galley.size().x + icon_width + close_width + 18.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());

    if selected {
        ui.painter().rect(rect, 6.0, colors.tab_selected, Stroke::new(1.0, colors.tab_edge), StrokeKind::Inside);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 6.0, colors.hover);
    }
    let middle = rect.center().y;
    if !icon.is_empty() {
        ui.painter().text(pos2(rect.left() + 9.0, middle), Align2::LEFT_CENTER, icon, theme::icon(15.0), tint);
    }
    let text_at = pos2(rect.left() + 9.0 + icon_width, middle - galley.size().y / 2.0);
    ui.painter().galley(text_at, galley, text_color);

    let mut closed = close && response.middle_clicked();
    if close && (selected || response.hovered()) {
        let target = Rect::from_center_size(pos2(rect.right() - 14.0, middle), Vec2::splat(16.0));
        let button = ui.interact(target, response.id.with("close"), Sense::click());
        if button.hovered() {
            ui.painter().rect_filled(target, 4.0, colors.hover);
        }
        ui.painter().text(
            target.center(),
            Align2::CENTER_CENTER,
            crate::icons::X,
            theme::icon(11.0),
            colors.text_muted,
        );
        button.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Close {title}")));
        closed |= button.clicked();
    }
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, title));
    TabResponse { clicked: response.clicked() && !closed, closed }
}

/// A dialog that blocks the window. Returns `None` while it stays open.
pub fn dialog<R>(ui: &Ui, id: &str, title: &str, width: f32, contents: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    let colors = palette(ui);
    let frame = Frame::new()
        .fill(if ui.visuals().dark_mode { colors.frame } else { colors.popup })
        .stroke(Stroke::new(1.0, colors.control_edge))
        .corner_radius(CornerRadius::same(ISLAND_RADIUS))
        .shadow(ui.visuals().window_shadow)
        .inner_margin(Margin::same(16));
    // IntelliJ dialogs block the window behind them without dimming it.
    let response =
        Modal::new(egui::Id::unique(id)).frame(frame).backdrop_color(Color32::TRANSPARENT).show(ui.ctx(), |ui| {
            ui.set_width(width);
            ui.label(egui::RichText::new(title).font(theme::title()));
            ui.add_space(8.0);
            contents(ui)
        });
    let dismissed = response.is_top_modal && !response.any_popup_open && ui.input(|i| i.key_pressed(Key::Escape));
    (response.inner, dismissed)
}

/// Lays out dialog buttons from the right edge, the default action first.
pub fn dialog_buttons<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(12.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), contents).inner
}
