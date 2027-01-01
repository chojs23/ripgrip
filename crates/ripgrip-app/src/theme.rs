//! Colours, fonts and metrics of the app.

use std::{
    borrow::Cow,
    collections::BTreeMap,
    rc::Rc,
    sync::{Arc, LazyLock},
};

use gpui_kit::{
    App, Context, Div, Empty, FontFallbacks, Global, Hsla, Pixels, Rems, SharedString, Stateful, Window,
    base::{Root, RootPlugin},
    component::{ActiveTheme as _, Colorize as _, Theme, ThemeMode, ThemeRegistry},
    font,
    prelude::*,
    px, rems, transparent_black,
};
use ripgrip_db::{Language, Look, Settings, SourceColor};
use serde_json::json;

use crate::{language, settings::settings, themes};

/// The library sizes its controls in rem and their text at 0.875 rem. With this many pixels in
/// a rem, that text is as large as ours.
const REM: f32 = 13. / 0.875;

/// A length that is this many pixels long without a zoom.
///
/// Every size of the interface is made with this, so that all of it grows with the zoom.
pub const fn dp(length: f32) -> Rems {
    rems(length / REM)
}

/// How large a length is now, for what is measured or painted by hand.
pub fn pixels(length: Rems, cx: &App) -> Pixels {
    length.to_pixels(cx.theme().font_size)
}

/// How much larger than usual everything is.
pub fn zoom(cx: &App) -> f32 {
    cx.theme().font_size / px(REM)
}

/// The corners of dialogs and menus.
const LARGE_RADIUS: Rems = dp(8.);
pub const ROW_HEIGHT: Rems = dp(24.);
pub const TITLE_BAR_HEIGHT: Rems = dp(40.);
pub const TOOLBAR_HEIGHT: Rems = dp(36.);
pub const TEXT: Rems = dp(13.);
pub const SMALL_TEXT: Rems = dp(12.);

/// The fonts that come with the app.
pub const TEXT_FONT: &str = "Inter";
pub const CODE_FONT: &str = "JetBrains Mono";

#[derive(Clone)]
pub struct Palette {
    /// Around the tabs: the title bar, the panels beside them and the status bar.
    pub frame: Hsla,
    /// What the user works on: editors, tables and their results.
    pub surface: Hsla,
    pub popup: Hsla,
    pub border: Hsla,
    pub control_edge: Hsla,
    pub hover: Hsla,
    pub selected: Hsla,
    pub selected_inactive: Hsla,
    /// Along the tab that is in front.
    pub tab_line: Hsla,

    pub text: Hsla,
    pub text_muted: Hsla,
    pub text_faint: Hsla,
    pub accent: Hsla,
    pub link: Hsla,
    pub danger: Hsla,
    pub warning: Hsla,
    /// Behind the letters of a name that the user has typed. They are black on it.
    pub found_letters: Hsla,
    pub success: Hsla,

    pub code: Hsla,
    pub keyword: Hsla,
    pub string: Hsla,
    pub number: Hsla,
    pub comment: Hsla,
    pub function: Hsla,
    pub property: Hsla,
    pub current_line: Hsla,
    pub line_number: Hsla,
    pub line_number_current: Hsla,
    pub code_selection: Hsla,
    /// Behind every usage of the name at the caret.
    pub usage: Hsla,
    /// Behind the bracket at the caret and the one that belongs to it.
    pub bracket: Hsla,

    /// Behind every other row, if the user wants that.
    pub stripe: Hsla,
    pub modified: Hsla,
    pub inserted: Hsla,
    pub deleted: Hsla,

    /// The series of a chart, in this order. People who see fewer colours can tell each one from
    /// the next.
    pub series: [Hsla; 8],
}

impl Palette {
    /// Behind something that the user has given this color, such as a row. Nothing shines through, so that it can have another one on top.
    pub fn row(&self, color: SourceColor) -> Hsla {
        self.surface.blend(source_color(color).opacity(0.16))
    }

    /// With other colours, by their ids. Someone may have written one by hand that is none.
    pub fn painted(&self, colors: &BTreeMap<String, String>) -> Self {
        let mut painted = self.clone();
        for paint in &PAINTS {
            if let Some(color) = colors.get(paint.id).and_then(|color| Hsla::parse_hex(color).ok()) {
                *(paint.of)(&mut painted) = color;
            }
        }
        painted
    }

    /// Every colour by its id, such as `#1e90ff`.
    pub fn codes(&self) -> BTreeMap<String, String> {
        let mut colors = self.clone();
        PAINTS.iter().map(|paint| (paint.id.to_owned(), (paint.of)(&mut colors).to_hex().to_lowercase())).collect()
    }

    pub fn is_color(code: &str) -> bool {
        Hsla::parse_hex(code).is_ok()
    }

    /// For what is on the accent, such as the label of a button.
    pub fn on_accent(&self) -> Hsla {
        let (white, black) = (gpui_kit::white(), rgb(0x141414));
        if contrast(self.accent, white) >= contrast(self.accent, black) { white } else { black }
    }

    /// Behind a text that the user has looked for.
    pub fn found(&self) -> Hsla {
        self.found_letters.opacity(0.45)
    }
}

/// A colour that a theme can have.
pub struct Paint {
    /// Stands for the colour in the files of themes, so it must stay the same.
    pub id: &'static str,
    pub label: &'static str,
    of: fn(&mut Palette) -> &mut Hsla,
}

pub static PAINTS: [Paint; 35] = [
    Paint { id: "frame", label: "Window", of: |colors| &mut colors.frame },
    Paint { id: "surface", label: "Editors and tables", of: |colors| &mut colors.surface },
    Paint { id: "popup", label: "Menus and dialogs", of: |colors| &mut colors.popup },
    Paint { id: "border", label: "Lines between areas", of: |colors| &mut colors.border },
    Paint { id: "control-edge", label: "Borders of fields", of: |colors| &mut colors.control_edge },
    Paint { id: "text", label: "Text", of: |colors| &mut colors.text },
    Paint { id: "text-muted", label: "Secondary text", of: |colors| &mut colors.text_muted },
    Paint { id: "text-faint", label: "Faint text", of: |colors| &mut colors.text_faint },
    Paint { id: "accent", label: "Buttons and focus", of: |colors| &mut colors.accent },
    Paint { id: "tab-line", label: "Line of the open tab", of: |colors| &mut colors.tab_line },
    Paint { id: "link", label: "Links", of: |colors| &mut colors.link },
    Paint { id: "hover", label: "Under the pointer", of: |colors| &mut colors.hover },
    Paint { id: "selected", label: "Selected rows", of: |colors| &mut colors.selected },
    Paint { id: "selected-inactive", label: "Selected rows without focus", of: |colors| &mut colors.selected_inactive },
    Paint { id: "found-letters", label: "Search matches", of: |colors| &mut colors.found_letters },
    Paint { id: "success", label: "Success", of: |colors| &mut colors.success },
    Paint { id: "warning", label: "Warnings", of: |colors| &mut colors.warning },
    Paint { id: "danger", label: "Errors", of: |colors| &mut colors.danger },
    Paint { id: "code", label: "Text of SQL and data", of: |colors| &mut colors.code },
    Paint { id: "keyword", label: "Keywords", of: |colors| &mut colors.keyword },
    Paint { id: "string", label: "Texts in quotes", of: |colors| &mut colors.string },
    Paint { id: "number", label: "Numbers", of: |colors| &mut colors.number },
    Paint { id: "comment", label: "Comments", of: |colors| &mut colors.comment },
    Paint { id: "function", label: "Functions", of: |colors| &mut colors.function },
    Paint { id: "property", label: "Columns", of: |colors| &mut colors.property },
    Paint { id: "current-line", label: "Line of the caret", of: |colors| &mut colors.current_line },
    Paint { id: "line-number", label: "Line numbers", of: |colors| &mut colors.line_number },
    Paint {
        id: "line-number-current",
        label: "Line number of the caret",
        of: |colors| &mut colors.line_number_current,
    },
    Paint { id: "code-selection", label: "Selected text", of: |colors| &mut colors.code_selection },
    Paint { id: "usage", label: "Usages of a name", of: |colors| &mut colors.usage },
    Paint { id: "bracket", label: "Brackets at the caret", of: |colors| &mut colors.bracket },
    Paint { id: "stripe", label: "Every other row", of: |colors| &mut colors.stripe },
    Paint { id: "modified", label: "Changed cells", of: |colors| &mut colors.modified },
    Paint { id: "inserted", label: "Added rows", of: |colors| &mut colors.inserted },
    Paint { id: "deleted", label: "Deleted rows", of: |colors| &mut colors.deleted },
];

impl Paint {
    pub fn now(&self, cx: &App) -> Hsla {
        *(self.of)(&mut Palette::clone(&palette(cx)))
    }
}

/// How well one can be told from the other, from 1 to 21, as the accessibility guidelines of the
/// web define it. Text needs 4.5.
pub fn contrast(one: Hsla, other: Hsla) -> f32 {
    let light = |color: Hsla| {
        let linear = |part: f32| if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) };
        let color = color.to_rgb();
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b) + 0.05
    };
    let (one, other) = (light(one), light(other));
    one.max(other) / one.min(other)
}

struct Current(Rc<Palette>);

impl Global for Current {}

fn rgb(hex: u32) -> Hsla {
    gpui_kit::rgb(hex).into()
}

pub static DARK: LazyLock<Palette> = LazyLock::new(|| Palette {
    frame: rgb(0x10181a),
    surface: rgb(0x161f22),
    popup: rgb(0x1c272a),
    border: rgb(0x283438),
    control_edge: rgb(0x43545a),
    hover: gpui_kit::white().opacity(0.09),
    selected: rgb(0x1a4346),
    selected_inactive: rgb(0x263337),
    tab_line: rgb(0x3fc3c7),
    text: rgb(0xdbe4e4),
    text_muted: rgb(0xa0b1b3),
    text_faint: rgb(0x6c7d80),
    accent: rgb(0x127a84),
    link: rgb(0x62cfe0),
    danger: rgb(0xf0817c),
    warning: rgb(0xdfa147),
    found_letters: rgb(0xd9ac4a),
    success: rgb(0x6cc26f),
    code: rgb(0xd5dfdf),
    keyword: rgb(0xc6adf8),
    string: rgb(0xedb06f),
    number: rgb(0x82c4f7),
    comment: rgb(0x7f9194),
    function: rgb(0x55d3b8),
    property: rgb(0xbccfd2),
    current_line: rgb(0x1b2629),
    line_number: rgb(0x5f7175),
    line_number_current: rgb(0xa5b5b7),
    code_selection: rgb(0x1b4b49),
    usage: rgb(0x27383c),
    bracket: rgb(0x3e5559),
    stripe: gpui_kit::white().opacity(0.035),
    modified: rgb(0x22425a),
    inserted: rgb(0x1f4a38),
    deleted: rgb(0x3a4548),
    series: [0x338ced, 0xe76624, 0x00a888, 0xd28e05, 0xe24d8b, 0x0aac23, 0x9887ef, 0xeb6263].map(rgb),
});

pub static LIGHT: LazyLock<Palette> = LazyLock::new(|| Palette {
    frame: rgb(0xf1f5f5),
    surface: rgb(0xffffff),
    popup: rgb(0xffffff),
    border: rgb(0xdce3e3),
    control_edge: rgb(0xbfcaca),
    hover: gpui_kit::black().opacity(0.07),
    selected: rgb(0xd3ede8),
    selected_inactive: rgb(0xe4ebeb),
    tab_line: rgb(0x0b7480),
    text: rgb(0x141d1e),
    text_muted: rgb(0x566567),
    text_faint: rgb(0x7d8b8d),
    accent: rgb(0x0b7480),
    link: rgb(0x0b6a86),
    danger: rgb(0xbf3a36),
    warning: rgb(0x955800),
    found_letters: rgb(0xffdb5c),
    success: rgb(0x2c8a3c),
    code: rgb(0x141d1e),
    keyword: rgb(0x6a3da6),
    string: rgb(0x9c4600),
    number: rgb(0x0b5fa5),
    comment: rgb(0x6b797c),
    function: rgb(0x086259),
    property: rgb(0x34505a),
    current_line: rgb(0xf2f8f8),
    line_number: rgb(0x8d9a9c),
    line_number_current: rgb(0x455456),
    code_selection: rgb(0xb9e2dd),
    usage: rgb(0xe0eaea),
    bracket: rgb(0xc2d3d2),
    stripe: gpui_kit::black().opacity(0.03),
    modified: rgb(0xcfe3f3),
    inserted: rgb(0xc9ecd2),
    deleted: rgb(0xdadfdf),
    series: [0x257de0, 0xf47230, 0x00b894, 0xf2a600, 0xee7fac, 0x008a17, 0x6a4ce2, 0xec4647].map(rgb),
});

/// The colours of the active theme.
pub fn palette(cx: &App) -> Rc<Palette> {
    cx.global::<Current>().0.clone()
}

/// Which themes are for the app as it is now.
pub fn mode(cx: &App) -> ripgrip_db::ThemeMode {
    made_for(cx.theme().mode)
}

fn made_for(mode: ThemeMode) -> ripgrip_db::ThemeMode {
    if mode.is_dark() { ripgrip_db::ThemeMode::Dark } else { ripgrip_db::ThemeMode::Light }
}

pub fn source_color(color: SourceColor) -> Hsla {
    rgb(match color {
        SourceColor::Red => 0xd14a4f,
        SourceColor::Orange => 0xc97a1c,
        SourceColor::Green => 0x3d9a4b,
        SourceColor::Blue => 0x3f7fd6,
        SourceColor::Violet => 0x9561cc,
    })
}

/// The colours for what leaves the app, such as a picture. It is often printed or put into a
/// document.
pub fn paper() -> &'static Palette {
    &LIGHT
}

/// The letters of the interface. A picture needs them too.
pub const TEXT_FONT_FILES: [&[u8]; 2] =
    [include_bytes!("../assets/fonts/Inter-Regular.ttf"), include_bytes!("../assets/fonts/Inter-SemiBold.ttf")];

/// Has to come before the component library starts. The library looks for a code font on the
/// computer, and stops the app on a Linux that has none of the fonts it knows. It does not
/// look when a theme already names a font.
pub fn add_fonts(cx: &mut App) {
    let code: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf");
    let fonts = TEXT_FONT_FILES.into_iter().chain([code]).map(Cow::Borrowed).collect();
    cx.text_system().add_fonts(fonts).expect("the bundled fonts are valid");
    let mut theme = Theme::default();
    theme.font_family = SharedString::new_static(TEXT_FONT);
    theme.mono_font_family = SharedString::new_static(CODE_FONT);
    cx.set_global(theme);
}

/// Lets our themes build on those of the library, which it only loads when there is none yet.
pub fn install(cx: &mut App) {
    let registry = ThemeRegistry::global(cx);
    let (light, dark) = (registry.default_light_theme().clone(), registry.default_dark_theme().clone());
    let theme = Theme::global_mut(cx);
    (theme.light_theme, theme.dark_theme) = (light, dark);
    Root::register_plugin(cx, |_, _| Characters);
}

/// Chinese, Japanese and Korean share many characters but write some of them differently. Without
/// a hint, the system draws them all like its own language does.
struct Characters;

impl Characters {
    fn fonts() -> Option<FontFallbacks> {
        // The macOS, Windows and Linux ones. A missing font would bring in another one.
        let [mac, windows, linux] = match language::current() {
            Language::Korean => ["Apple SD Gothic Neo", "Malgun Gothic", "Noto Sans CJK KR"],
            Language::Japanese => ["Hiragino Sans", "Yu Gothic UI", "Noto Sans CJK JP"],
            Language::SimplifiedChinese => ["PingFang SC", "Microsoft YaHei UI", "Noto Sans CJK SC"],
            _ => return None,
        };
        let font = if cfg!(target_os = "macos") {
            mac
        } else if cfg!(windows) {
            windows
        } else {
            linux
        };
        Some(FontFallbacks::from_fonts(vec![font.to_owned()]))
    }
}

impl RootPlugin for Characters {
    fn style(&self, surface: &mut Stateful<Div>, _: &mut Window, _: &mut App) {
        surface.text_style().font_fallbacks = Self::fonts();
    }

    fn has_open_layers(&self, _: &App) -> bool {
        false
    }
}

impl Render for Characters {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// Everything is this much larger while the user shows it to others.
const PRESENTED: f32 = 1.5;

#[derive(Default)]
struct Presented(bool);

impl Global for Presented {}

pub fn present(on: bool, cx: &mut App) {
    cx.set_global(Presented(on));
    apply(&settings(cx).clone(), cx);
}

/// Makes all windows look as the user wants.
pub fn apply(settings: &Settings, cx: &mut App) {
    let mode = match settings.look {
        Look::System => cx.window_appearance().into(),
        Look::Light => ThemeMode::Light,
        Look::Dark => ThemeMode::Dark,
    };
    let colors = Rc::new(themes::chosen(made_for(mode), settings).colors);
    cx.set_global(Current(colors.clone()));
    let text_font = installed(settings.text_font.as_deref(), TEXT_FONT, cx);
    let code_font = installed(settings.code_font.as_deref(), CODE_FONT, cx);
    let is_presented = cx.try_global::<Presented>().is_some_and(|presented| presented.0);
    // This loads the colours of the library again, so ours have to come after it.
    Theme::change(mode, None, cx);
    Theme::update(cx, |theme| {
        style(theme, &colors);
        let zoom = settings.zoom as f32 / 100. * if is_presented { PRESENTED } else { 1. };
        theme.font_size = px(REM * zoom);
        theme.mono_font_size = px(settings.code_size as f32 * zoom);
        theme.radius = px(4. * zoom);
        theme.radius_lg = pixels_at(LARGE_RADIUS, zoom);
        (theme.font_family, theme.mono_font_family) = (text_font, code_font);
    });
}

fn pixels_at(length: Rems, zoom: f32) -> Pixels {
    length.to_pixels(px(REM * zoom))
}

/// The font that the user wants, as long as it is there. Without any font that it knows, the
/// system could draw no text at all.
fn installed(wanted: Option<&str>, usual: &'static str, cx: &App) -> SharedString {
    let is_there = |name: &&str| cx.text_system().all_font_names().iter().any(|installed| installed == name);
    wanted.filter(is_there).map_or(SharedString::new_static(usual), |name| name.to_owned().into())
}

/// The font of everything else.
pub fn text_font(cx: &App) -> SharedString {
    cx.theme().font_family.clone()
}

/// The font of SQL and data.
pub fn code_font(cx: &App) -> SharedString {
    cx.theme().mono_font_family.clone()
}

/// The size of SQL and data.
pub fn code_text(cx: &App) -> Pixels {
    cx.theme().mono_font_size
}

/// The width of a digit. In a code font, all letters are as wide.
pub fn code_glyph(cx: &App) -> Pixels {
    let (text, size) = (cx.text_system(), code_text(cx));
    let font = text.resolve_font(&font(code_font(cx)));
    text.ch_advance(font, size).unwrap_or(size * 0.6)
}

/// The height of a line of data. It is [`ROW_HEIGHT`] for the usual size.
pub fn code_row_height(cx: &App) -> Pixels {
    (pixels(ROW_HEIGHT, cx) + (code_text(cx) - pixels(TEXT, cx)) * 1.6).round()
}

/// Gives the component library our colours.
fn style(theme: &mut Theme, p: &Palette) {
    theme.list.active_highlight = false;

    let none = transparent_black();
    let c = &mut theme.colors;
    (c.background, c.foreground) = (p.surface, p.text);
    (c.muted, c.muted_foreground) = (p.selected_inactive, p.text_muted);
    (c.border, c.input, c.ring) = (p.border, p.control_edge, p.accent);
    (c.caret, c.selection) = (p.text, p.code_selection);
    (c.accent, c.accent_foreground) = (p.selected, p.text);
    (c.popover, c.popover_foreground) = (p.popup, p.text);
    (c.primary, c.primary_hover, c.primary_active) = (p.accent, p.accent, p.accent);
    c.primary_foreground = p.on_accent();
    (c.button_primary, c.button_primary_hover, c.button_primary_active) = (p.accent, p.accent, p.accent);
    c.button_primary_foreground = p.on_accent();
    (c.button, c.button_hover, c.button_active) = (none, p.hover, p.selected_inactive);
    c.button_foreground = p.text;
    (c.secondary, c.secondary_hover, c.secondary_active) = (none, p.hover, p.selected_inactive);
    c.secondary_foreground = p.text;
    (c.link, c.link_hover, c.link_active) = (p.link, p.link, p.link);
    (c.danger, c.warning, c.success) = (p.danger, p.warning, p.success);
    (c.list, c.list_active, c.list_hover) = (none, p.selected, p.hover);
    (c.table, c.table_head, c.table_head_foreground) = (p.surface, p.surface, p.text);
    // The grid draws its own lines and backgrounds, one cell at a time.
    (c.table_row_border, c.table_hover, c.table_active) = (none, none, none);
    (c.title_bar, c.title_bar_border) = (p.frame, none);
    (c.scrollbar, c.scrollbar_thumb) = (none, p.text_faint.opacity(0.5));
    c.scrollbar_thumb_hover = p.text_faint;
    (c.drag_border, c.drop_target, c.window_border) = (p.accent, p.selected, p.border);
    (c.tab, c.tab_bar, c.tab_bar_segmented, c.tab_active) = (none, p.frame, p.frame, p.selected);
    (c.tab_foreground, c.tab_active_foreground) = (p.text_muted, p.text);
    (c.slider_bar, c.slider_thumb, c.progress_bar) = (p.accent, p.text, p.accent);
    (c.list_head, c.list_even, c.skeleton) = (none, none, p.selected_inactive);
    // A dialog blocks the window behind it without dimming it. What it is about stays readable.
    c.overlay = none;

    let editor = &mut Arc::make_mut(&mut theme.highlight_theme).style;
    (editor.editor_background, editor.editor_foreground) = (Some(p.surface), Some(p.code));
    (editor.editor_gutter_background, editor.editor_active_line) = (Some(p.surface), Some(p.current_line));
    (editor.editor_line_number, editor.editor_active_line_number) = (Some(p.line_number), Some(p.line_number_current));
    // The fields of a syntax style are private. JSON is the way in.
    editor.syntax = serde_json::from_value(json!({
        "keyword": { "color": p.keyword },
        "string": { "color": p.string },
        "number": { "color": p.number },
        "comment": { "color": p.comment },
        "function": { "color": p.function },
        "property": { "color": p.property },
        "link_text": { "color": p.link },
    }))
    .expect("the names are those of the library");
    // The marks under errors and warnings, and the notes that explain them.
    editor.status = serde_json::from_value(json!({
        "error": p.danger, "error.background": p.popup, "error.border": p.border,
        "warning": p.warning, "warning.background": p.popup, "warning.border": p.border,
    }))
    .expect("the names are those of the library");
}
