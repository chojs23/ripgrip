//! The app in another language.

use std::{collections::BTreeSet, fs, path::Path};

use proc_macro2::{TokenStream, TokenTree};
use ripgrip_db::Language;

use super::*;
use crate::{
    about,
    action::{grouped, size_text},
    keys,
    language::{self, PLURAL, Words, counted, fill, of_locale, values, words},
    settings_dialog::ITEMS,
};

/// The tests give the names in English. In an app of another language, something can also have a
/// translated one.
pub fn names(label: &str) -> Vec<String> {
    let mut names = vec![label.to_owned()];
    if let Some(words) = words(language::current()) {
        names.extend(translations(words, label));
    }
    names
}

/// The translations of a text that can have values in it, such as "Rename table orders". Several
/// can fit equally well: "2 changed" is made from a count, but looks like a name, too.
fn translations(words: &Words, text: &str) -> Vec<String> {
    if let Some(translated) = words.texts.get(text).or_else(|| words.messages.get(text)) {
        return vec![translated.clone()];
    }
    // The source has only the singular of what it counts.
    let is_count = |text: &str| text.starts_with(|c: char| c.is_ascii_digit());
    let singular = text.strip_suffix('s').filter(|_| is_count(text)).unwrap_or(text);
    let fits = words.texts.iter().filter_map(|(pattern, other)| Some((other, values(pattern, singular)?)));
    let fits: Vec<_> =
        fits.map(|(other, values)| (values.iter().map(|(_, value)| value.len()).sum(), other, values)).collect();
    let least: Option<usize> = fits.iter().map(|(open, ..)| *open).min();
    let best = fits.into_iter().filter(|(open, ..)| Some(*open) == least);
    best.map(|(_, other, values)| {
        let (one, many) = other.split_once(PLURAL).unwrap_or((other, other));
        let other = if singular == text { one } else { many };
        let translated = |value: &str| {
            translations(words, value).pop().filter(|_| is_count(value)).unwrap_or_else(|| value.to_owned())
        };
        let values: Vec<_> = values.into_iter().map(|(name, value)| (name, translated(value))).collect();
        fill(other, &values.iter().map(|(name, value)| (*name, value as &dyn std::fmt::Display)).collect::<Vec<_>>())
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
    // The database part puts its messages together, so a text of it can be a part of one here.
    let literals = Source::read(&["../ripgrip-db/src", "../ripgrip-sql/src"]).literals;
    let says_something = |text: &&String| text.chars().filter(|c| c.is_alphabetic()).count() > 3;
    let literals: Vec<_> = literals.iter().filter(says_something).collect();
    let is_said = |text: &str| literals.iter().any(|said| *said == text || values(said, text).is_some());

    let mut said_elsewhere: Option<BTreeSet<&String>> = None;
    for (language, name) in &language::ALL[1..] {
        let words = words(*language).unwrap();
        let known: BTreeSet<_> = words.texts.keys().cloned().collect();
        assert_eq!(used.difference(&known).collect::<Vec<_>>(), [""; 0], "are not in the file for {name}");
        assert_eq!(known.difference(&used).collect::<Vec<_>>(), [""; 0], "are only in the file for {name}");

        let messages: Vec<_> =
            words.messages.iter().chain(words.patterns.iter().map(|(text, other)| (text, other))).collect();
        let said: BTreeSet<_> = messages.iter().map(|(text, _)| *text).collect();
        match &said_elsewhere {
            Some(elsewhere) => assert_eq!(&said, elsewhere, "the messages for {name}"),
            None => {
                let unknown: Vec<_> = said.iter().filter(|text| !is_said(text)).collect();
                assert!(unknown.is_empty(), "{unknown:?} are in the file for {name}, but not in the source");
                said_elsewhere = Some(said);
            }
        }
        for (english, other) in words.texts.iter().chain(messages) {
            for form in other.split(PLURAL) {
                assert_eq!(places(english), places(form), "{english} in the file for {name}");
            }
        }
    }
}

#[test]
fn the_app_starts_in_the_language_of_the_system() {
    let languages =
        ["ko-KR", "ja_JP.UTF-8", "zh-Hans-HK", "zh_TW", "de-AT", "es-419", "fr", "pt-BR", ""].map(of_locale);
    use Language::*;
    let expected = [Korean, Japanese, SimplifiedChinese, English, German, Spanish, French, English, English];
    assert_eq!(languages, expected);
}

#[test]
fn counts_have_the_forms_of_the_language() {
    let rows = |language| {
        language::apply(language);
        [0, 1, 2].map(|count| counted(count, "row"))
    };
    assert_eq!(rows(Language::German), ["0 Zeilen", "1 Zeile", "2 Zeilen"]);
    assert_eq!(rows(Language::French), ["0 ligne", "1 ligne", "2 lignes"]);
    assert_eq!(rows(Language::Korean), ["행 0개", "행 1개", "행 2개"]);
}

#[test]
fn numbers_have_the_signs_of_the_language() {
    let numbers = |language| {
        language::apply(language);
        [grouped(3401), size_text(1_887_437)]
    };
    assert_eq!(numbers(Language::English), ["3,401", "1.8 MB"]);
    assert_eq!(numbers(Language::German), ["3.401", "1,8 MB"]);
    assert_eq!(numbers(Language::French), ["3\u{a0}401", "1,8 MB"]);
}

#[test]
fn the_manual_opens_in_the_language_of_the_app() {
    for (language, name) in language::ALL {
        language::apply(language);
        let address = about::manual();
        let folder = address.strip_prefix("https://ripgrip.dev/manual/").unwrap();
        assert_eq!(folder.is_empty(), language == Language::English, "{name}");
        let pages = if folder.is_empty() { "en" } else { folder };
        assert!(Path::new("../../docs").join(pages).join("index.md").exists(), "{address}");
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
