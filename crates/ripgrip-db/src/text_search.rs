//! Finds a text in files, and replaces it.

use std::{ops::Range, path::PathBuf};

use ignore::WalkBuilder;
use regex::{Captures, Regex, RegexBuilder};
use ripgrip_sql::{Dialect, Edit, Fit, Pattern};

use crate::{DbError, ErrorKind, Result};

/// The longest part of a line that a list shows, and how much of it comes before what was found.
const SHOWN: usize = 300;
const BEFORE: usize = 60;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextQuery {
    pub text: String,
    pub match_case: bool,
    pub whole_words: bool,
    pub is_regex: bool,
    /// The text is a [`Pattern`].
    pub is_pattern: bool,
}

pub enum TextSearch {
    Text { regex: Regex, is_regex: bool },
    Pattern { text: String, match_case: bool },
}

/// A place that was found, and what is needed to write something else there.
enum Found<'t> {
    Text(Captures<'t>),
    Pattern(Fit),
}

impl Found<'_> {
    fn range(&self) -> Range<usize> {
        match self {
            Found::Text(found) => found.get_match().range(),
            Found::Pattern(fit) => fit.range.clone(),
        }
    }
}

/// A line with at least one place that was looked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundLine {
    /// The first line is 1.
    pub number: usize,
    /// The first place, in the whole text.
    pub place: Range<usize>,
    /// How many places start in this line.
    pub count: usize,
    /// The line, or a part of it if it is long.
    pub text: String,
    /// The places in `text`.
    pub marks: Vec<Range<usize>>,
}

impl TextSearch {
    pub fn new(query: &TextQuery) -> Result<Self> {
        if query.is_pattern {
            return Ok(Self::Pattern { text: query.text.clone(), match_case: query.match_case });
        }
        let pattern = if query.is_regex { query.text.clone() } else { regex::escape(&query.text) };
        // This also works for a text that starts or ends with a sign, unlike `\b`.
        let pattern = if query.whole_words { format!(r"\b{{start-half}}(?:{pattern})\b{{end-half}}") } else { pattern };
        let regex = RegexBuilder::new(&pattern).case_insensitive(!query.match_case).multi_line(true).build();
        let regex = regex.map_err(|error| {
            // The lines before show the pattern, which is not all the user's own.
            let error = error.to_string();
            let reason = error.rsplit("error: ").next().unwrap_or_default().trim();
            DbError::new(ErrorKind::Query, reason)
        })?;
        Ok(Self::Text { regex, is_regex: query.is_regex })
    }

    /// A pattern depends on the language of the text, unlike the others.
    fn pattern(&self, dialect: Dialect) -> Option<Pattern> {
        match self {
            Self::Text { .. } => None,
            Self::Pattern { text, match_case } => Pattern::new(text, dialect, *match_case),
        }
    }

    fn found<'t>(&self, text: &'t str, pattern: Option<&Pattern>) -> Vec<Found<'t>> {
        match self {
            // What `a*` finds between the letters is of no use.
            Self::Text { regex, .. } => {
                regex.captures_iter(text).filter(|found| !found.get_match().is_empty()).map(Found::Text).collect()
            }
            Self::Pattern { .. } => {
                pattern.into_iter().flat_map(|pattern| pattern.find(text)).map(Found::Pattern).collect()
            }
        }
    }

    pub fn lines(&self, text: &str, dialect: Dialect) -> Vec<FoundLine> {
        match self {
            // The groups are of no interest here, and it is faster without them.
            Self::Text { regex, .. } => {
                lines_with(text, regex.find_iter(text).map(|found| found.range()).filter(|place| !place.is_empty()))
            }
            Self::Pattern { .. } => {
                lines_with(text, self.found(text, self.pattern(dialect).as_ref()).iter().map(Found::range))
            }
        }
    }

    /// Replaces every place, or only those of one line. That one has to be as it was found.
    /// The number says how many places change. There is no edit if the text has none.
    pub fn replace(&self, text: &str, dialect: Dialect, with: &str, only: Option<&FoundLine>) -> Option<(Edit, usize)> {
        let pattern = self.pattern(dialect);
        let part = match only {
            Some(line) => {
                let current = self.lines(text, dialect);
                let index = current.iter().position(|other| other == line)?;
                line.place.start..current.get(index + 1).map_or(text.len(), |next| next.place.start)
            }
            None => 0..text.len(),
        };
        let mut edit: Option<Edit> = None;
        let mut count = 0;
        for found in self.found(text, pattern.as_ref()) {
            let place = found.range();
            if !part.contains(&place.start) {
                continue;
            }
            let edit = edit.get_or_insert_with(|| Edit { range: place.start..place.start, text: String::new() });
            edit.text.push_str(&text[edit.range.end..place.start]);
            match (&found, &pattern) {
                (Found::Text(found), _) if matches!(self, Self::Text { is_regex: true, .. }) => {
                    found.expand(with, &mut edit.text);
                }
                (Found::Pattern(fit), Some(pattern)) => edit.text.push_str(&pattern.fill(with, text, fit)),
                _ => edit.text.push_str(with),
            }
            edit.range.end = place.end;
            count += 1;
        }
        Some((edit?, count))
    }
}

/// The lines of a text that these places start in. They come in its order.
pub fn lines_with(text: &str, places: impl IntoIterator<Item = Range<usize>>) -> Vec<FoundLine> {
    let mut lines: Vec<FoundLine> = Vec::new();
    // The line of the last place, and where the shown part of it starts.
    let (mut number, mut line, mut offset) = (1, 0..0, 0);
    for place in places {
        if lines.is_empty() || place.start > line.end {
            number += text[line.start..place.start].matches('\n').count();
            let start = text[..place.start].rfind('\n').map_or(0, |end| end + 1);
            line = start..text[start..].find('\n').map_or(text.len(), |length| start + length);
            let shown = shown(&text[line.clone()], place.start - start);
            offset = start + shown.start;
            let text = text[line.clone()][shown].to_owned();
            lines.push(FoundLine { number, place: place.clone(), count: 0, text, marks: Vec::new() });
        }
        let found = lines.last_mut().expect("there is one by now");
        found.count += 1;
        // A place can go on after the shown part, and also start there.
        let mark = place.start - offset..(place.end - offset).min(found.text.len());
        if mark.start < mark.end {
            found.marks.push(mark);
        }
    }
    lines
}

/// The part of a line that a list shows, so that the place is in it.
fn shown(line: &str, place: usize) -> Range<usize> {
    let indent = line.len() - line.trim_start().len();
    let start = match line.len() - indent <= SHOWN {
        // What was found can be in the indentation.
        true => indent.min(place),
        false => line.floor_char_boundary(place.saturating_sub(BEFORE)),
    };
    start..line.floor_char_boundary(start + SHOWN)
}

/// All files in the folders, without hidden ones and those that Git ignores.
pub fn files_in(folders: &[PathBuf], max_size: u64) -> impl Iterator<Item = PathBuf> + Send + use<> {
    let walk = folders.split_first().map(|(first, folders)| {
        let mut walk = WalkBuilder::new(first);
        for folder in folders {
            walk.add(folder);
        }
        walk.follow_links(true).max_filesize(Some(max_size)).sort_by_file_name(Ord::cmp).build()
    });
    // A folder that cannot be read has no files for this.
    let entries = walk.into_iter().flatten().flatten();
    entries.filter(|entry| entry.file_type().is_some_and(|kind| kind.is_file())).map(|entry| entry.into_path())
}

/// Sorts `V2.sql` before `V10.sql`.
pub fn natural_key(name: &str) -> Vec<(String, usize, String)> {
    let mut key = Vec::new();
    let mut rest = name;
    while !rest.is_empty() {
        let text = rest.find(|letter: char| letter.is_ascii_digit()).unwrap_or(rest.len());
        let (word, after) = rest.split_at(text);
        let (number, after) = after.split_at(after.find(|c: char| !c.is_ascii_digit()).unwrap_or(after.len()));
        // Of two numbers without zeros at the start, the longer one is larger.
        let number = number.trim_start_matches('0');
        key.push((word.to_lowercase(), number.len(), number.to_owned()));
        rest = after;
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(text: &str, change: impl FnOnce(&mut TextQuery)) -> TextSearch {
        let mut query = TextQuery { text: text.into(), ..TextQuery::default() };
        change(&mut query);
        TextSearch::new(&query).unwrap()
    }

    #[test]
    fn files_with_numbers_are_in_the_order_of_the_numbers() {
        let mut names = ["V10__c.sql", "V2__b.sql", "V1__a.sql", "V002_1.sql"];
        names.sort_by_cached_key(|name| natural_key(name));
        assert_eq!(names, ["V1__a.sql", "V002_1.sql", "V2__b.sql", "V10__c.sql"]);
    }

    #[test]
    fn finds_lines_with_all_their_places() {
        let text = "SELECT id\n  FROM orders o, Orders p\nWHERE orders_id = 1";
        let lines = search("orders", |_| {}).lines(text, Dialect::Postgres);
        assert_eq!(lines.iter().map(|line| (line.number, line.count)).collect::<Vec<_>>(), [(2, 2), (3, 1)]);
        assert_eq!((&*lines[0].text, &*lines[0].marks), ("FROM orders o, Orders p", &[5..11, 15..21][..]));
        assert_eq!(&text[lines[1].place.clone()], "orders");
        let exact = search("orders", |query| (query.match_case, query.whole_words) = (true, true));
        assert_eq!(exact.lines(text, Dialect::Postgres).iter().map(|line| line.count).collect::<Vec<_>>(), [1]);
        // Only the part of a long line around the place is shown.
        let long = format!("{}orders{}", "가".repeat(500), "나".repeat(500));
        let line = search("orders", |_| {}).lines(&long, Dialect::Postgres).remove(0);
        assert!(line.text.len() <= SHOWN && &line.text[line.marks[0].clone()] == "orders", "{line:?}");
    }

    #[test]
    fn replaces_all_places_or_those_of_one_line() {
        let text = "a_1 a_2\nb\na_3";
        let numbers = search(r"a_(\d)", |query| query.is_regex = true);
        let lines = numbers.lines(text, Dialect::Postgres);
        let change = |only| {
            let (edit, count) = numbers.replace(text, Dialect::Postgres, "${1}x", only).unwrap();
            let mut text = text.to_owned();
            text.replace_range(edit.range, &edit.text);
            (text, count)
        };
        assert_eq!(change(None), ("1x 2x\nb\n3x".into(), 3));
        assert_eq!(change(Some(&lines[0])), ("1x 2x\nb\na_3".into(), 2));
        assert_eq!(change(Some(&lines[1])), ("a_1 a_2\nb\n3x".into(), 1));
        // Without a regular expression, `$` has no meaning.
        let (edit, _) = search("b", |_| {}).replace(text, Dialect::Postgres, "$1", None).unwrap();
        assert_eq!(edit.text, "$1");
    }

    #[test]
    fn replaces_sql_of_a_form() {
        let text = "SELECT nvl(a, 0),\n  NVL( max(b), \"c\" ) FROM t";
        let search = search("nvl($a$, $b$)", |query| query.is_pattern = true);
        assert_eq!(search.lines(text, Dialect::Postgres).len(), 2);
        let (edit, count) = search.replace(text, Dialect::Postgres, "coalesce($a$, $b$)", None).unwrap();
        assert_eq!((&*edit.text, count), ("coalesce(a, 0),\n  coalesce(max(b), \"c\")", 2));
    }
}
