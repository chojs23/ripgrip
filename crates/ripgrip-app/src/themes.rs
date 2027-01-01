//! The themes to choose from: those that come with the app, and those that the user has made or
//! got from others.

use std::{collections::BTreeMap, fs, path::Path, sync::LazyLock};

use gpui_kit::SharedString;
use ripgrip_db::{Look, OwnTheme, Settings, ThemeId, ThemeMode, Themes};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    files::file_name,
    language::tr,
    theme::{DARK, LIGHT, PAINTS, Paint, Palette},
};

#[derive(Clone)]
pub struct Theme {
    pub id: ThemeId,
    pub name: SharedString,
    pub mode: ThemeMode,
    pub colors: Palette,
}

/// A theme that goes from one user to another. Colours that are not in it are those of ripgrip.
#[derive(Serialize, Deserialize)]
struct ThemeFile {
    name: String,
    mode: ThemeMode,
    #[serde(default)]
    colors: BTreeMap<String, String>,
}

/// More than any theme needs. A large file was chosen by mistake.
const MAX_SIZE: u64 = 1024 * 1024;

static BUILT_IN: LazyLock<Vec<Theme>> = LazyLock::new(|| {
    let own = |id: &str, name: &'static str, mode, colors: &Palette| Theme {
        id: ThemeId::BuiltIn(id.to_owned()),
        name: name.into(),
        mode,
        colors: colors.clone(),
    };
    let mut themes = vec![
        own(Themes::LIGHT, "ripgrip Light", ThemeMode::Light, &LIGHT),
        own(Themes::DARK, "ripgrip Dark", ThemeMode::Dark, &DARK),
    ];
    macro_rules! files {
        ($($id:literal)*) => {
            [$(($id, include_str!(concat!("../assets/themes/", $id, ".json")))),*]
        };
    }
    let files = files!["catppuccin-latte" "catppuccin-mocha" "dracula" "gruvbox-dark" "gruvbox-light" "nord" "rose-pine"
        "rose-pine-dawn" "solarized-dark" "solarized-light" "tokyo-night"];
    themes.extend(files.map(|(id, text)| {
        let file: ThemeFile = serde_json::from_str(text).expect("the bundled themes are valid");
        let colors = usual(file.mode).painted(&file.colors);
        Theme { id: ThemeId::BuiltIn(id.to_owned()), name: file.name.into(), mode: file.mode, colors }
    }));
    themes
});

fn usual(mode: ThemeMode) -> &'static Palette {
    match mode {
        ThemeMode::Light => &LIGHT,
        ThemeMode::Dark => &DARK,
    }
}

impl From<&OwnTheme> for Theme {
    fn from(own: &OwnTheme) -> Self {
        let base =
            BUILT_IN.iter().find(|theme| matches!(&theme.id, ThemeId::BuiltIn(id) if Some(id) == own.base.as_ref()));
        let base = base.map_or(usual(own.mode), |theme| &theme.colors);
        Self {
            id: ThemeId::Own(own.id),
            name: own.name.clone().into(),
            mode: own.mode,
            colors: base.painted(&own.colors),
        }
    }
}

impl Theme {
    pub fn is_built_in(&self) -> bool {
        matches!(self.id, ThemeId::BuiltIn(_))
    }

    /// Writes it for others.
    pub fn export(&self, path: &Path) -> Result<(), String> {
        let file = ThemeFile { name: self.name.to_string(), mode: self.mode, colors: self.colors.codes() };
        let text = serde_json::to_string_pretty(&file).expect("it only has texts");
        fs::write(path, text + "\n").map_err(|error| format!("{}: {error}", path.display()))
    }
}

/// All of them, the built-in ones first.
fn all(settings: &Settings) -> impl Iterator<Item = Theme> {
    BUILT_IN.iter().cloned().chain(settings.themes.own.iter().map(Theme::from))
}

pub fn of_mode(mode: ThemeMode, settings: &Settings) -> Vec<Theme> {
    all(settings).filter(|theme| theme.mode == mode).collect()
}

/// The one that the user has chosen. It may have come from a newer version of the app, which has
/// themes that are not here.
pub fn chosen(mode: ThemeMode, settings: &Settings) -> Theme {
    let mut themes = of_mode(mode, settings);
    let place = themes.iter().position(|theme| theme.id == *settings.themes.of(mode));
    themes.swap_remove(place.unwrap_or_default())
}

pub fn choose(theme: &Theme, settings: &mut Settings) {
    settings.themes.set(theme.mode, theme.id.clone());
    // The app is always light, for example, and the theme is dark. Nothing would seem to happen.
    if settings.look != Look::System {
        settings.look = look(theme.mode);
    }
}

pub fn look(mode: ThemeMode) -> Look {
    match mode {
        ThemeMode::Light => Look::Light,
        ThemeMode::Dark => Look::Dark,
    }
}

/// Makes one that the user can change, and chooses it.
pub fn copy(theme: &Theme, settings: &mut Settings) {
    let (base, colors) = match &theme.id {
        ThemeId::BuiltIn(id) => (Some(id.clone()), BTreeMap::new()),
        ThemeId::Own(id) => {
            let own = settings.themes.own.iter().find(|own| own.id == *id);
            own.map(|own| (own.base.clone(), own.colors.clone())).unwrap_or_default()
        }
    };
    add(OwnTheme { id: Uuid::new_v4(), name: theme.name.to_string(), mode: theme.mode, base, colors }, settings);
}

fn add(mut theme: OwnTheme, settings: &mut Settings) {
    theme.name = free_name(&theme.name, settings);
    choose(&Theme::from(&theme), settings);
    settings.themes.own.push(theme);
}

/// "Nord" becomes "Nord 2" if there is one already.
fn free_name(wanted: &str, settings: &Settings) -> String {
    let is_taken = |name: &str| all(settings).any(|theme| theme.name == name);
    if !is_taken(wanted) {
        return wanted.to_owned();
    }
    let numbered = wanted.rsplit_once(' ').filter(|(name, number)| number.parse::<u32>().is_ok() && is_taken(name));
    let name = numbered.map_or(wanted, |(name, _)| name);
    (2..).map(|number| format!("{name} {number}")).find(|name| !is_taken(name)).expect("the numbers do not end")
}

/// Changes a colour of the chosen theme, or takes that of its base again. Built-in themes stay as
/// they are, so the user gets a copy.
pub fn paint(paint: &Paint, color: Option<String>, mode: ThemeMode, settings: &mut Settings) {
    let theme = chosen(mode, settings);
    if theme.is_built_in() {
        copy(&theme, settings);
    }
    let id = settings.themes.of(mode).clone();
    let Some(own) = settings.themes.own.iter_mut().find(|own| ThemeId::Own(own.id) == id) else { return };
    match color {
        Some(color) => own.colors.insert(paint.id.to_owned(), color),
        None => own.colors.remove(paint.id),
    };
}

/// Whether the chosen theme was made from another one, which has another colour there.
pub fn is_painted(paint: &Paint, mode: ThemeMode, settings: &Settings) -> bool {
    let id = settings.themes.of(mode);
    let own = settings.themes.own.iter().find(|own| ThemeId::Own(own.id) == *id);
    own.is_some_and(|own| own.base.is_some() && own.colors.contains_key(paint.id))
}

pub fn rename(id: &ThemeId, name: &str, settings: &mut Settings) {
    if let Some(own) = settings.themes.own.iter_mut().find(|own| ThemeId::Own(own.id) == *id) {
        own.name = name.to_owned();
    }
}

pub fn remove(id: &ThemeId, settings: &mut Settings) {
    let Some(place) = settings.themes.own.iter().position(|own| ThemeId::Own(own.id) == *id) else { return };
    let OwnTheme { mode, base, .. } = settings.themes.own.remove(place);
    if settings.themes.of(mode) == id {
        let next = base.map_or_else(|| Themes::default().of(mode).clone(), ThemeId::BuiltIn);
        settings.themes.set(mode, next);
    }
}

/// Adds the theme of a file, and chooses it.
pub fn import(path: &Path, settings: &mut Settings) -> Result<(), String> {
    let file = file_name(path);
    let problem = |error: &dyn std::fmt::Display| tr!("{file} is not a theme: {error}", file, error);
    let size = fs::metadata(path).map_err(|error| problem(&error))?.len();
    if size > MAX_SIZE {
        return Err(problem(&tr!("it is too large")));
    }
    let text = fs::read_to_string(path).map_err(|error| problem(&error))?;
    let theme: ThemeFile = serde_json::from_str(&text).map_err(|error| problem(&error))?;
    let is_known = |id: &String| PAINTS.iter().any(|paint| paint.id == id);
    let mut colors = theme.colors;
    // A newer version can have more colours.
    colors.retain(|id, _| is_known(id));
    if let Some((id, color)) = colors.iter().find(|(_, color)| !Palette::is_color(color)) {
        return Err(problem(&tr!("“{color}” for {id} is not a color such as #1e90ff", color, id)));
    }
    let name = theme.name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = if name.is_empty() { file.trim_end_matches(".json").to_owned() } else { name };
    let painted = usual(theme.mode).painted(&colors).codes();
    let is_same = |old: &Theme| old.name == name && old.mode == theme.mode && old.colors.codes() == painted;
    let same = all(settings).find(is_same);
    match same {
        Some(same) => choose(&same, settings),
        None => add(OwnTheme { id: Uuid::new_v4(), name, mode: theme.mode, base: None, colors }, settings),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::Colorize as _;

    use crate::theme::contrast;

    use super::*;

    #[test]
    fn texts_are_readable_in_every_built_in_theme() {
        for Theme { name, colors: c, .. } in BUILT_IN.iter() {
            let texts = [c.text, c.text_muted];
            let code = [c.code, c.keyword, c.string, c.number, c.function, c.property, c.link, c.danger, c.warning];
            let on_window = texts.iter().flat_map(|text| [c.frame, c.surface, c.popup].map(|ground| (*text, ground)));
            let on_marks = [c.selected, c.code_selection, c.modified, c.inserted, c.deleted].map(|mark| (c.code, mark));
            let in_editor = code.iter().flat_map(|text| [(*text, c.surface), (*text, c.current_line)]);
            let on_button = (c.on_accent(), c.accent);
            for (text, ground) in on_window.chain(on_marks).chain(in_editor).chain([on_button]) {
                let contrast = contrast(text, ground);
                assert!(contrast >= 4.4, "{name}: {} on {} has {contrast}", text.to_hex(), ground.to_hex());
            }
        }
    }
}
