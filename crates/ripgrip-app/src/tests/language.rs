//! The app in another language.

use std::{collections::BTreeSet, fs, path::Path};

use proc_macro2::{TokenStream, TokenTree};

use super::*;
use crate::{
    keys,
    language::{KOREAN, fill, is_korean, values},
    settings_dialog::ITEMS,
};

/// The tests give the names in English. In a Korean app, something can also have a translated one.
pub fn names(label: &str) -> Vec<String> {
    let mut names = vec![label.to_owned()];
    if is_korean() {
        names.extend(in_korean(label));
    }
    names
}

/// The translations of a text that can have values in it, such as "Rename table orders". Several
/// can fit equally well: "2 changed" is made from a count, but looks like a name, too.
fn in_korean(text: &str) -> Vec<String> {
    if let Some(korean) = KOREAN.texts.get(text).or_else(|| KOREAN.messages.get(text)) {
        return vec![korean.clone()];
    }
    // The source has only the singular of what it counts.
    let is_count = |text: &str| text.starts_with(|c: char| c.is_ascii_digit());
    let singular = text.strip_suffix('s').filter(|_| is_count(text)).unwrap_or(text);
    let fits = KOREAN.texts.iter().filter_map(|(pattern, korean)| Some((korean, values(pattern, singular)?)));
    let fits: Vec<_> =
        fits.map(|(korean, values)| (values.iter().map(|(_, value)| value.len()).sum(), korean, values)).collect();
    let least: Option<usize> = fits.iter().map(|(open, ..)| *open).min();
    let best = fits.into_iter().filter(|(open, ..)| Some(*open) == least);
    best.map(|(_, korean, values)| {
        let translated =
            |value: &str| in_korean(value).pop().filter(|_| is_count(value)).unwrap_or_else(|| value.to_owned());
        let values: Vec<_> = values.into_iter().map(|(name, value)| (name, translated(value))).collect();
        fill(korean, &values.iter().map(|(name, value)| (*name, value as &dyn std::fmt::Display)).collect::<Vec<_>>())
    })
    .collect()
}

/// What the source has to say to a user.
#[derive(Default)]
struct Source {
    /// Those in `tr!`.
    texts: BTreeSet<String>,
    literals: BTreeSet<String>,
}

impl Source {
    fn read(folders: &[&str]) -> Self {
        let mut source = Self::default();
        let mut folders: Vec<_> =
            folders.iter().map(|folder| Path::new(env!("CARGO_MANIFEST_DIR")).join(folder)).collect();
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|extension| extension == "rs") {
                    source.visit(fs::read_to_string(path).unwrap().parse().unwrap());
                }
            }
        }
        source
    }

    fn visit(&mut self, tokens: TokenStream) {
        let tokens: Vec<_> = tokens.into_iter().collect();
        let is = |index: Option<usize>, text: &str| index.is_some_and(|index| tokens[index].to_string() == text);
        for (index, token) in tokens.iter().enumerate() {
            let (before, earlier) = (index.checked_sub(1), index.checked_sub(2));
            match token {
                TokenTree::Group(group) => {
                    let mut inside = group.stream().into_iter();
                    if is(before, "!") && is(earlier, "tr") {
                        self.texts.extend(inside.next().as_ref().and_then(text_of));
                    } else if is(before, "counted") {
                        self.texts.extend(inside.last().as_ref().and_then(text_of).map(|noun| noun_text(&noun)));
                    }
                    self.visit(group.stream());
                }
                _ => {
                    let text = text_of(token);
                    if is(before, ":") && is(earlier, "noun") {
                        self.texts.extend(text.as_deref().map(noun_text));
                    }
                    self.literals.extend(text);
                }
            }
        }
    }
}

fn text_of(token: &TokenTree) -> Option<String> {
    syn::parse_str::<syn::LitStr>(&token.to_string()).ok().map(|text| text.value())
}

fn noun_text(noun: &str) -> String {
    format!("{{count}} {noun}")
}

/// The names of the `{places}` in a text.
fn places(text: &str) -> BTreeSet<&str> {
    let names = text.split('{').skip(1).filter_map(|rest| rest.split_once('}')).map(|(name, _)| name);
    names.filter(|name| name.chars().all(|c| c.is_ascii_lowercase())).collect()
}

#[test]
fn every_text_has_a_translation() {
    let mut used = Source::read(&["src"]).texts;
    let labels = Driver::open().act(|_, cx| keys::commands(cx).iter().map(|command| command.label).collect::<Vec<_>>());
    let settings = ITEMS.iter().flat_map(|item| [item.label, item.words, item.group]).filter(|text| !text.is_empty());
    used.extend(labels.into_iter().chain(settings).map(str::to_owned));
    let known: BTreeSet<_> = KOREAN.texts.keys().cloned().collect();
    assert_eq!(used.difference(&known).collect::<Vec<_>>(), [""; 0], "are not in ko.json");
    assert_eq!(known.difference(&used).collect::<Vec<_>>(), [""; 0], "are in ko.json, but not in the source");

    // The database part puts its messages together, so a text of it can be a part of one here.
    let literals = Source::read(&["../ripgrip-db/src", "../ripgrip-sql/src"]).literals;
    let says_something = |text: &&String| text.chars().filter(|c| c.is_alphabetic()).count() > 3;
    let literals: Vec<_> = literals.iter().filter(says_something).collect();
    let messages = || KOREAN.messages.iter().chain(KOREAN.patterns.iter().map(|(text, korean)| (text, korean)));
    let is_said = |text: &str| literals.iter().any(|said| *said == text || values(said, text).is_some());
    let unknown: Vec<_> = messages().map(|(text, _)| text).filter(|text| !is_said(text)).collect();
    assert_eq!(unknown, [""; 0], "are in ko.json, but not in the source");

    for (english, korean) in KOREAN.texts.iter().chain(messages()) {
        assert_eq!(places(english), places(korean), "{english}");
    }
}

#[test]
fn the_app_speaks_korean_at_once_and_after_a_restart() {
    let mut app = Driver::open();
    app.open_tree_item("shop");
    app.open_tree_item("orders");
    app.until_role(Role::ColumnHeader, "total");
    app.click("Settings");
    app.click("Language");
    app.click_role(Role::MenuItem, "한국어");
    app.until_role(Role::ListItem, "단축키");
    app.screenshot("korean settings");
    app.key("escape");
    app.until_label("데이터베이스 탐색기");
    app.screenshot("korean");
    app.key("secondary-q");

    let mut app = Driver::start(app.folder);
    app.until_role(Role::ColumnHeader, "total");
    app.click_cell("total", 1, 1);
    app.key("secondary-backspace");
    app.key("secondary-w");
    app.until_label("탭을 닫을까요?");
    app.screenshot("korean question");
}
