//! Colours, fonts and metrics of the IntelliJ "Islands" look.
//!
//! The values follow the Islands Light and Islands Dark themes, as documented by
//! the openidea project (Apache-2.0). No JetBrains icons or product assets are
//! bundled. The code font, JetBrains Mono, is open source (OFL).

use std::sync::Arc;

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Theme,
    Visuals, vec2,
};
use rdg_db::SourceColor;

pub const ISLAND_RADIUS: u8 = 10;
pub const ISLAND_GAP: f32 = 6.0;
pub const ROW_HEIGHT: f32 = 24.0;
pub const TITLE_BAR_HEIGHT: f32 = 40.0;
pub const TOOLBAR_HEIGHT: f32 = 36.0;

pub struct Palette {
    /// The window behind the islands.
    pub frame: Color32,
    /// Panels that hold content.
    pub island: Color32,
    pub popup: Color32,
    pub border: Color32,
    pub control_edge: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub selected_inactive: Color32,
    pub tab_selected: Color32,
    pub tab_edge: Color32,

    pub text: Color32,
    pub text_muted: Color32,
    pub text_faint: Color32,
    pub accent: Color32,
    pub link: Color32,
    pub danger: Color32,
    pub warning: Color32,
    pub success: Color32,

    pub code: Color32,
    pub keyword: Color32,
    pub string: Color32,
    pub number: Color32,
    pub comment: Color32,
    pub function: Color32,
    pub property: Color32,
    pub current_line: Color32,
    pub line_number: Color32,
    pub line_number_current: Color32,
    pub code_selection: Color32,

    pub modified: Color32,
    pub inserted: Color32,
    pub deleted: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

static DARK: Palette = Palette {
    frame: rgb(0x26282c),
    island: rgb(0x191a1c),
    popup: rgb(0x26282c),
    border: rgb(0x2b2d31),
    control_edge: rgb(0x40434a),
    hover: Color32::from_rgba_premultiplied(0x17, 0x17, 0x17, 0x17),
    selected: rgb(0x2a4371),
    selected_inactive: rgb(0x33353b),
    tab_selected: rgb(0x233558),
    tab_edge: rgb(0x2e4d89),
    text: rgb(0xd1d3d9),
    text_muted: rgb(0x8c8f95),
    text_faint: rgb(0x5f6269),
    accent: rgb(0x3871e1),
    link: rgb(0x71a1fe),
    danger: rgb(0xf57e84),
    warning: rgb(0xd59637),
    success: rgb(0x6db083),
    code: rgb(0xbcbec4),
    keyword: rgb(0xcf8e6d),
    string: rgb(0x6aab73),
    number: rgb(0x2aacb8),
    comment: rgb(0x7a7e85),
    function: rgb(0x56a8f5),
    property: rgb(0xc77dbb),
    current_line: rgb(0x1f2024),
    line_number: rgb(0x4b5059),
    line_number_current: rgb(0xa1a3ab),
    code_selection: rgb(0x214283),
    modified: rgb(0x385570),
    inserted: rgb(0x294436),
    deleted: rgb(0x484a4a),
};

static LIGHT: Palette = Palette {
    frame: rgb(0xe9eaee),
    island: rgb(0xffffff),
    popup: rgb(0xffffff),
    border: rgb(0xe9eaee),
    control_edge: rgb(0xd1d3d9),
    hover: Color32::from_rgba_premultiplied(0, 0, 0, 0x12),
    selected: rgb(0xd0dffe),
    selected_inactive: rgb(0xe9eaee),
    tab_selected: rgb(0xe3ebfe),
    tab_edge: rgb(0xa7c5ff),
    text: rgb(0x000000),
    text_muted: rgb(0x6c707e),
    text_faint: rgb(0x9fa2a8),
    accent: rgb(0x3871e1),
    link: rgb(0x2f5eb9),
    danger: rgb(0xc54e58),
    warning: rgb(0xa56906),
    success: rgb(0x338555),
    code: rgb(0x080808),
    keyword: rgb(0x0033b3),
    string: rgb(0x067d17),
    number: rgb(0x1750eb),
    comment: rgb(0x8c8c8c),
    function: rgb(0x00627a),
    property: rgb(0x871094),
    current_line: rgb(0xf5f8fe),
    line_number: rgb(0xaeb3c2),
    line_number_current: rgb(0x767a8a),
    code_selection: rgb(0xa6d2ff),
    modified: rgb(0xc2d8f2),
    inserted: rgb(0xbee6be),
    deleted: rgb(0xd6d6d6),
};

/// The colours of the active theme.
pub fn palette(ui: &egui::Ui) -> &'static Palette {
    palette_for(ui.visuals().dark_mode)
}

pub fn palette_for(dark: bool) -> &'static Palette {
    if dark { &DARK } else { &LIGHT }
}

pub fn source_color(color: SourceColor) -> Color32 {
    match color {
        SourceColor::Red => rgb(0xdb5c5c),
        SourceColor::Orange => rgb(0xd9822b),
        SourceColor::Green => rgb(0x57965c),
        SourceColor::Blue => rgb(0x548af7),
        SourceColor::Violet => rgb(0x955ae0),
    }
}

pub fn body() -> FontId {
    FontId::proportional(13.0)
}

pub fn small() -> FontId {
    FontId::proportional(12.0)
}

pub fn title() -> FontId {
    FontId::new(13.0, FontFamily::Name("semibold".into()))
}

pub fn code() -> FontId {
    FontId::monospace(13.0)
}

/// Icons have a font family of their own. Inter uses some of the same code points
/// for other symbols, so a shared family would show the wrong picture.
pub fn icon(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    for theme in [Theme::Dark, Theme::Light] {
        let palette = palette_for(theme == Theme::Dark);
        ctx.set_visuals_of(theme, visuals(palette, theme == Theme::Dark));
    }
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, title()),
            (TextStyle::Body, body()),
            (TextStyle::Button, body()),
            (TextStyle::Small, small()),
            (TextStyle::Monospace, code()),
        ]
        .into();
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(12.0, 4.0);
        style.spacing.interact_size.y = ROW_HEIGHT;
        style.spacing.menu_margin = Margin::same(6);
        style.spacing.scroll.fade.strength = 0.0;
        // IntelliJ changes state at once. Fading would make the tool feel slower.
        style.animation_time = 0.0;
    });
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let bundled: [(&str, &'static [u8]); 3] = [
        ("inter", include_bytes!("../assets/fonts/Inter-Regular.ttf")),
        ("inter-semibold", include_bytes!("../assets/fonts/Inter-SemiBold.ttf")),
        ("jetbrains-mono", include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")),
    ];
    for (name, bytes) in bundled {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
    }
    fonts.families.get_mut(&FontFamily::Proportional).expect("default family").insert(0, "inter".into());
    fonts.families.get_mut(&FontFamily::Monospace).expect("default family").insert(0, "jetbrains-mono".into());
    fonts.font_data.insert("phosphor".into(), Arc::new(egui_phosphor::Variant::Regular.font_data()));
    fonts.families.insert(FontFamily::Name("icons".into()), vec!["phosphor".into()]);

    let mut semibold = fonts.families[&FontFamily::Proportional].clone();
    semibold.insert(0, "inter-semibold".into());
    fonts.families.insert(FontFamily::Name("semibold".into()), semibold);
    fonts
}

fn visuals(palette: &Palette, dark: bool) -> Visuals {
    let mut visuals = if dark { Visuals::dark() } else { Visuals::light() };
    visuals.override_text_color = Some(palette.text);
    visuals.weak_text_color = Some(palette.text_muted);
    visuals.panel_fill = palette.frame;
    visuals.window_fill = palette.popup;
    visuals.window_stroke = Stroke::new(1.0, palette.control_edge);
    visuals.window_corner_radius = CornerRadius::same(ISLAND_RADIUS);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.popup_shadow =
        Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(if dark { 110 } else { 31 }) };
    visuals.window_shadow = visuals.popup_shadow;
    visuals.extreme_bg_color = palette.island;
    visuals.text_edit_bg_color = Some(palette.island);
    visuals.faint_bg_color = palette.current_line;
    visuals.hyperlink_color = palette.link;
    visuals.error_fg_color = palette.danger;
    visuals.warn_fg_color = palette.warning;
    visuals.selection.bg_fill = palette.code_selection;
    // egui paints all selected text in this one color, so SQL loses its highlighting
    // while it is selected.
    visuals.selection.stroke = Stroke::new(1.0, palette.text);

    let radius = CornerRadius::same(4);
    let edge = Stroke::new(1.0, palette.control_edge);
    for (widget, fill) in [
        (&mut visuals.widgets.noninteractive, palette.island),
        (&mut visuals.widgets.inactive, palette.island),
        (&mut visuals.widgets.hovered, palette.selected_inactive),
        (&mut visuals.widgets.active, palette.selected_inactive),
        (&mut visuals.widgets.open, palette.selected_inactive),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = edge;
        widget.fg_stroke = Stroke::new(1.0, palette.text);
        widget.corner_radius = radius;
        widget.expansion = 0.0;
    }
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, palette.border);
    visuals
}
