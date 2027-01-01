//! Which theme the app has, and the themes of the user.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SavedThemes")]
pub struct Themes {
    /// While the app is light.
    pub light: ThemeId,
    pub dark: ThemeId,
    /// Made by the user, or imported.
    pub own: Vec<OwnTheme>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ThemeId {
    Own(Uuid),
    /// Comes with the app, such as `nord`.
    BuiltIn(String),
}

/// Every theme is made for one of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeMode {
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnTheme {
    pub id: Uuid,
    pub name: String,
    pub mode: ThemeMode,
    /// The built-in theme that it was made from. It has the colours that are not in `colors`.
    pub base: Option<String>,
    /// By the id of the colour, such as `"#cf8e6d"`.
    pub colors: BTreeMap<String, String>,
}

impl Themes {
    pub const LIGHT: &'static str = "ripgrip-light";
    pub const DARK: &'static str = "ripgrip-dark";

    pub fn of(&self, mode: ThemeMode) -> &ThemeId {
        match mode {
            ThemeMode::Light => &self.light,
            ThemeMode::Dark => &self.dark,
        }
    }

    pub fn set(&mut self, mode: ThemeMode, id: ThemeId) {
        match mode {
            ThemeMode::Light => self.light = id,
            ThemeMode::Dark => self.dark = id,
        }
    }
}

impl Default for Themes {
    fn default() -> Self {
        Self { light: light(), dark: dark(), own: Vec::new() }
    }
}

fn light() -> ThemeId {
    ThemeId::BuiltIn(Themes::LIGHT.to_owned())
}

fn dark() -> ThemeId {
    ThemeId::BuiltIn(Themes::DARK.to_owned())
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SavedThemes {
    Chosen {
        #[serde(default = "light")]
        light: ThemeId,
        #[serde(default = "dark")]
        dark: ThemeId,
        #[serde(default)]
        own: Vec<OwnTheme>,
    },
    /// There were only two themes at first, and the user could change their colours.
    Changed { light: BTreeMap<String, String>, dark: BTreeMap<String, String> },
}

impl From<SavedThemes> for Themes {
    fn from(saved: SavedThemes) -> Self {
        let (light, dark) = match saved {
            SavedThemes::Chosen { light, dark, own } => return Self { light, dark, own },
            SavedThemes::Changed { light, dark } => (light, dark),
        };
        let mut themes = Self::default();
        let changed = [
            (ThemeMode::Light, Self::LIGHT, "ripgrip Light 2", light),
            (ThemeMode::Dark, Self::DARK, "ripgrip Dark 2", dark),
        ];
        for (mode, base, name, colors) in changed {
            if !colors.is_empty() {
                let (id, base) = (Uuid::new_v4(), Some(base.to_owned()));
                themes.set(mode, ThemeId::Own(id));
                themes.own.push(OwnTheme { id, name: name.to_owned(), mode, base, colors });
            }
        }
        themes
    }
}

#[cfg(test)]
mod tests {
    use crate::Settings;

    use super::*;

    #[test]
    fn colors_changed_in_an_older_version_become_a_theme() {
        let old = r##"{"colors": {"light": {}, "dark": {"keyword": "#FF0000"}}}"##;
        let Themes { light, dark, own } = serde_json::from_str::<Settings>(old).unwrap().themes;
        assert_eq!(light, ThemeId::BuiltIn("ripgrip-light".into()));
        let [theme] = own.try_into().unwrap();
        assert_eq!(dark, ThemeId::Own(theme.id));
        assert_eq!((theme.mode, theme.base.as_deref()), (ThemeMode::Dark, Some("ripgrip-dark")));
        assert_eq!(theme.colors["keyword"], "#FF0000");
    }
}
