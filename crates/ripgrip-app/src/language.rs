//! The texts of the app in the language of the user.
//!
//! The source has every text in English, inside [`tr!`]. A file in `assets/languages` has the
//! same texts in another language. A test finds the ones that it lacks.
//!
//! The database part of the app knows no languages. Its messages are translated by
//! [`message`] where they are shown.

use std::{borrow::Cow, cell::Cell, collections::HashMap, fmt::Display, sync::LazyLock};

use ripgrip_db::{Isolation, Language};
use serde::Deserialize;

/// Between the word for one and the word for several.
pub const PLURAL: &str = " | ";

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

/// The languages of the app, and what those who speak them call them.
pub const ALL: [(Language, &str); 7] = [
    (Language::English, "English"),
    (Language::German, "Deutsch"),
    (Language::Spanish, "Español"),
    (Language::French, "Français"),
    (Language::Korean, "한국어"),
    (Language::Japanese, "日本語"),
    (Language::SimplifiedChinese, "简体中文"),
];

/// None for English, as the source already has it. The first call for a language takes a moment.
pub fn words(language: Language) -> Option<&'static Words> {
    macro_rules! read {
        ($code:literal) => {{
            static WORDS: LazyLock<Words> =
                LazyLock::new(|| Words::read(include_str!(concat!("../assets/languages/", $code, ".json"))));
            Some(&*WORDS)
        }};
    }
    match language {
        Language::System | Language::English => None,
        Language::Korean => read!("ko"),
        Language::Japanese => read!("ja"),
        Language::SimplifiedChinese => read!("zh"),
        Language::Spanish => read!("es"),
        Language::German => read!("de"),
        Language::French => read!("fr"),
    }
}

/// What the files and the manual of a language are called. None for English, as with [`words`].
pub fn code(language: Language) -> Option<&'static str> {
    Some(match language {
        Language::System | Language::English => return None,
        Language::Korean => "ko",
        Language::Japanese => "ja",
        Language::SimplifiedChinese => "zh",
        Language::Spanish => "es",
        Language::German => "de",
        Language::French => "fr",
    })
}

thread_local! {
    // Only the UI thread makes texts. This way, tests can use several languages at once.
    static CURRENT: Cell<Language> = const { Cell::new(Language::English) };
}

/// Makes the texts that are drawn from now on appear in this language.
pub fn apply(language: Language) {
    CURRENT.set(match language {
        // Tests look for English texts, whatever the language of the computer is.
        Language::System if cfg!(test) => Language::English,
        Language::System => of_locale(&sys_locale::get_locale().unwrap_or_default()),
        language => language,
    });
}

/// The one that the texts are in now, so never [`Language::System`].
pub fn current() -> Language {
    CURRENT.get()
}

/// The sign between thousands and the one before the decimals. A German reads "3,401 keys" as about three.
pub fn number_signs() -> [&'static str; 2] {
    match current() {
        Language::German => [".", ","],
        Language::Spanish | Language::French => ["\u{a0}", ","],
        _ => [",", "."],
    }
}

/// A number with one decimal, for people. Values from a database stay as they are.
pub fn tenths(number: f64) -> String {
    format!("{number:.1}").replace('.', number_signs()[1])
}

/// The language for a name such as "de-AT" or "zh_Hans_CN".
pub fn of_locale(locale: &str) -> Language {
    let locale = locale.to_lowercase().replace('_', "-");
    let has = |part: &str| locale.split('-').any(|other| other == part);
    match locale.split('-').next().unwrap_or_default() {
        "ko" => Language::Korean,
        "ja" => Language::Japanese,
        "es" => Language::Spanish,
        "de" => Language::German,
        "fr" => Language::French,
        // Those who write traditional characters get English, as they would not want the simplified ones.
        "zh" if has("hans") || !["hant", "tw", "hk", "mo"].iter().any(|part| has(part)) => Language::SimplifiedChinese,
        _ => Language::English,
    }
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
    words(current()).and_then(|words| words.texts.get(text)).map_or(text, String::as_str)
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

/// The levels have the names of SQL in every language.
pub fn isolation_label(level: Option<Isolation>) -> &'static str {
    level.map_or_else(|| tr!("Default"), Isolation::label)
}

/// "30 s", "5 min", "2 h", for times that the user has chosen.
pub fn time_span(seconds: u64) -> String {
    match seconds {
        seconds if seconds > 0 && seconds.is_multiple_of(3600) => tr!("{hours} h", hours = seconds / 3600),
        seconds if seconds > 0 && seconds.is_multiple_of(60) => tr!("{minutes} min", minutes = seconds / 60),
        _ => tr!("{seconds} s", seconds),
    }
}

/// "1 row", "2 rows". A language with a plural has both forms in its file: "{count} Zeile | {count} Zeilen".
pub fn counted(count: impl ToString, noun: &str) -> String {
    let count = count.to_string();
    let is_one = count == "1" || count == "0" && current() == Language::French;
    match words(current()).and_then(|words| words.texts.get(&format!("{{count}} {noun}"))) {
        Some(forms) => {
            let (one, many) = forms.split_once(PLURAL).unwrap_or((forms, forms));
            fill(if is_one { one } else { many }, &[("count", &count)])
        }
        None => format!("{count} {noun}{}", if is_one { "" } else { "s" }),
    }
}

/// A message from the database part of the app. What a server says stays as it is.
pub fn message(text: &str) -> Cow<'_, str> {
    let Some(words) = words(current()) else { return text.into() };
    if !text.contains('\n') {
        return words.message(text);
    }
    // Several messages can be below each other.
    text.split('\n').map(|line| words.message(line)).collect::<Vec<_>>().join("\n").into()
}

impl Words {
    fn read(file: &str) -> Self {
        let mut words: Self = serde_json::from_str(file).expect("the file of the app is valid");
        let has_places = |text: &str| parts(text).count() > 1 && !text.contains("{\"");
        let own_text = |text: &str| parts(text).map(str::len).sum::<usize>();
        let mut patterns: Vec<_> = words.messages.extract_if(|text, _| has_places(text)).collect();
        patterns.sort_by(|(a, _), (b, _)| own_text(b).cmp(&own_text(a)).then_with(|| a.cmp(b)));
        words.patterns = patterns;
        words
    }

    fn message<'a>(&'a self, line: &'a str) -> Cow<'a, str> {
        if let Some(translated) = self.messages.get(line) {
            return translated.into();
        }
        let found = self.patterns.iter().find_map(|(pattern, translated)| Some((values(pattern, line)?, translated)));
        let Some((values, translated)) = found else { return line.into() };
        // These are messages as well.
        let values = values.into_iter().map(|(name, value)| match name {
            "problem" | "reason" | "hint" => (name, self.message(value).into_owned()),
            // Otherwise this is the name of one.
            "table" if value == "each table" => (name, self.message(value).into_owned()),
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
