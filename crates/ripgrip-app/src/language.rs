//! The texts of the app in the language of the user.
//!
//! The source has every text in English, inside [`tr!`]. A file in `assets/languages` has the
//! same texts in another language. A test finds the ones that it lacks.
//!
//! The database part of the app knows no languages. Its messages are translated by
//! [`message`] where they are shown.

use std::{borrow::Cow, cell::Cell, collections::HashMap, fmt::Display, sync::LazyLock};

use ripgrip_db::Language;
use serde::Deserialize;

/// The words of a language.
#[derive(Deserialize)]
pub struct Words {
    /// Those of [`tr!`].
    pub texts: HashMap<String, String>,
    /// Those of the database part.
    pub messages: HashMap<String, String>,
    /// The messages with places, and those with the most text of their own first. The first
    /// one that fits is then the one that fits best.
    #[serde(skip)]
    pub patterns: Vec<(String, String)>,
}

pub static KOREAN: LazyLock<Words> = LazyLock::new(|| {
    let mut words: Words =
        serde_json::from_str(include_str!("../assets/languages/ko.json")).expect("the file of the app is valid");
    let has_places = |text: &str| parts(text).count() > 1 && !text.contains("{\"");
    let own_text = |text: &str| parts(text).map(str::len).sum::<usize>();
    let mut patterns: Vec<_> = words.messages.extract_if(|text, _| has_places(text)).collect();
    patterns.sort_by(|(a, _), (b, _)| own_text(b).cmp(&own_text(a)).then_with(|| a.cmp(b)));
    words.patterns = patterns;
    words
});

thread_local! {
    // Only the UI thread makes texts. This way, tests can use several languages at once.
    static CURRENT: Cell<Option<&'static Words>> = const { Cell::new(None) };
}

/// Makes the texts that are drawn from now on appear in this language.
pub fn apply(language: Language) {
    let is_korean = match language {
        Language::System => system_is_korean(),
        Language::English => false,
        Language::Korean => true,
    };
    CURRENT.set(is_korean.then(|| &*KOREAN));
}

/// For the names that are not from this app, such as those of cities.
pub fn is_korean() -> bool {
    CURRENT.get().is_some()
}

fn system_is_korean() -> bool {
    // Tests look for English texts, whatever the language of the computer is.
    !cfg!(test) && sys_locale::get_locale().is_some_and(|locale| locale.starts_with("ko"))
}

/// A text of the app in the language of the user.
///
/// ```text
/// tr!("Close Tab")
/// tr!("{rows} imported into {name}", rows = counted(count, "row"), name)
/// ```
macro_rules! tr {
    ($text:literal) => {
        $crate::language::text($text)
    };
    ($text:literal, $($name:ident $(= $value:expr)?),+ $(,)?) => {
        $crate::language::fill(
            $crate::language::text($text),
            &[$((stringify!($name), &$crate::language::tr!(@value $name $($value)?))),+],
        )
    };
    (@value $name:ident) => { $name };
    (@value $name:ident $value:expr) => { $value };
}
pub(crate) use tr;

/// What [`tr!`] looks up. A text without a translation stays English.
pub fn text(text: &'static str) -> &'static str {
    CURRENT.get().and_then(|words| words.texts.get(text)).map_or(text, String::as_str)
}

/// Puts the values into their `{places}`.
pub fn fill(text: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut filled = String::with_capacity(text.len() + 16 * values.len());
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        filled.push_str(&rest[..start]);
        rest = &rest[start..];
        let value = rest.find('}').and_then(|end| {
            let (_, value) = values.iter().find(|(name, _)| *name == &rest[1..end])?;
            Some((end + 1, value))
        });
        match value {
            Some((end, value)) => {
                filled.push_str(&value.to_string());
                rest = &rest[end..];
            }
            // Some texts have a brace of their own, such as an example of JSON.
            None => {
                filled.push('{');
                rest = &rest[1..];
            }
        }
    }
    filled + rest
}

/// "30 s", "5 min", "2 h", for times that the user has chosen.
pub fn time_span(seconds: u64) -> String {
    match seconds {
        seconds if seconds > 0 && seconds.is_multiple_of(3600) => tr!("{hours} h", hours = seconds / 3600),
        seconds if seconds > 0 && seconds.is_multiple_of(60) => tr!("{minutes} min", minutes = seconds / 60),
        _ => tr!("{seconds} s", seconds),
    }
}

/// "1 row", "2 rows".
pub fn counted(count: impl ToString, noun: &str) -> String {
    let count = count.to_string();
    let words = CURRENT.get().and_then(|words| words.texts.get(&format!("{{count}} {noun}")));
    match words {
        Some(words) => fill(words, &[("count", &count)]),
        None => format!("{count} {noun}{}", if count == "1" { "" } else { "s" }),
    }
}

/// A message from the database part of the app. What a server says stays as it is.
pub fn message(text: &str) -> Cow<'_, str> {
    let Some(words) = CURRENT.get() else { return text.into() };
    if !text.contains('\n') {
        return words.message(text);
    }
    // Several messages can be below each other.
    text.split('\n').map(|line| words.message(line)).collect::<Vec<_>>().join("\n").into()
}

impl Words {
    fn message<'a>(&'a self, line: &'a str) -> Cow<'a, str> {
        if let Some(translated) = self.messages.get(line) {
            return translated.into();
        }
        let found = self.patterns.iter().find_map(|(pattern, translated)| Some((values(pattern, line)?, translated)));
        let Some((values, translated)) = found else { return line.into() };
        // These are messages as well.
        let values = values.into_iter().map(|(name, value)| match name {
            "problem" | "reason" => (name, self.message(value).into_owned()),
            _ => (name, value.to_string()),
        });
        let values: Vec<_> = values.collect();
        let values: Vec<_> = values.iter().map(|(name, value)| (*name, value as &dyn Display)).collect();
        fill(translated, &values).into()
    }
}

/// The text between the places of a pattern.
fn parts(pattern: &str) -> impl Iterator<Item = &str> {
    pattern.split('{').enumerate().map(|(index, part)| match index {
        0 => part,
        _ => part.split_once('}').map_or(part, |(_, own)| own),
    })
}

/// What stands at the places of a pattern, if the text looks like it.
pub fn values<'a>(pattern: &'a str, text: &'a str) -> Option<Vec<(&'a str, &'a str)>> {
    let mut places = pattern.split('{');
    let mut rest = text.strip_prefix(places.next()?)?;
    let mut values = Vec::new();
    let mut places = places.peekable();
    while let Some(place) = places.next() {
        let (name, own) = place.split_once('}')?;
        let end = if places.peek().is_none() { rest.strip_suffix(own)?.len() } else { rest.find(own)? };
        if end == 0 {
            return None;
        }
        values.push((name, &rest[..end]));
        rest = &rest[end + own.len()..];
    }
    rest.is_empty().then_some(values)
}
