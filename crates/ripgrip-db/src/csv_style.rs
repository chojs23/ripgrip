//! How a file with separated values looks. The user can make such styles, for programs that
//! want something else than a usual CSV file.

use serde::{Deserialize, Serialize};

use crate::{
    csv::CsvFormat,
    text_file::{Charset, LineBreak},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CsvStyle {
    pub name: String,
    pub delimiter: char,
    /// Stands around a value with the delimiter in it. Inside, it is written twice.
    pub quote: char,
    pub quote_all: bool,
    /// What stands for NULL. If this is empty, an empty text gets quotes to be different.
    pub null: String,
    /// The first line has the names of the columns.
    pub has_header: bool,
    pub line_break: LineBreak,
    pub charset: Charset,
}

impl Default for CsvStyle {
    fn default() -> Self {
        Self {
            name: String::new(),
            delimiter: ',',
            quote: '"',
            quote_all: false,
            null: String::new(),
            has_header: true,
            line_break: LineBreak::Lf,
            charset: Charset::UTF_8,
        }
    }
}

impl CsvStyle {
    pub const QUOTES: [char; 2] = ['"', '\''];

    pub fn tabs() -> Self {
        Self { delimiter: '\t', ..Self::default() }
    }

    /// Reading a file goes byte by byte, so other letters are no delimiters.
    pub fn is_delimiter(letter: char) -> bool {
        letter.is_ascii() && !matches!(letter, '\n' | '\r' | '\0') && !Self::QUOTES.contains(&letter)
    }

    /// Reads what the user has typed. Some delimiters cannot be typed, so `\t` is a tab, and
    /// `\x1f` the character with this number.
    pub fn delimiter_from(text: &str) -> Option<char> {
        let mut letters = text.chars();
        let letter = match (letters.next()?, letters.as_str()) {
            (letter, "") => letter,
            ('\\', "t") => '\t',
            ('\\', number) => u8::from_str_radix(number.strip_prefix('x')?, 16).ok()?.into(),
            _ => return None,
        };
        Some(letter).filter(|letter| Self::is_delimiter(*letter))
    }

    /// The text that gives this delimiter.
    pub fn delimiter_text(&self) -> String {
        match self.delimiter {
            '\t' => "\\t".to_owned(),
            letter if letter.is_control() => format!("\\x{:02x}", u32::from(letter)),
            letter => letter.to_string(),
        }
    }

    /// Someone may have edited the settings by hand.
    pub(crate) fn is_valid(&self) -> bool {
        Self::is_delimiter(self.delimiter) && Self::QUOTES.contains(&self.quote)
    }

    /// How to read a file of this style.
    pub fn format(&self) -> CsvFormat {
        CsvFormat {
            delimiter: self.delimiter as u8,
            quote: self.quote as u8,
            null: self.null.clone(),
            encoding: self.charset.encoding,
            has_header: self.has_header,
        }
    }

    /// One record, with the end of its line.
    pub fn line(&self, cells: impl Iterator<Item = Option<String>>) -> String {
        let mut line = String::new();
        for (index, cell) in cells.enumerate() {
            if index > 0 {
                line.push(self.delimiter);
            }
            let Some(cell) = cell else {
                line += &self.null;
                continue;
            };
            // Without the quotes it would be read as NULL.
            let is_like_null = cell == self.null;
            let is_special = |letter| letter == self.delimiter || letter == self.quote || matches!(letter, '\n' | '\r');
            if self.quote_all || is_like_null || cell.contains(is_special) {
                line.push(self.quote);
                line += &cell.replace(self.quote, &String::from_iter([self.quote; 2]));
                line.push(self.quote);
            } else {
                line += &cell;
            }
        }
        line + self.line_break.text()
    }
}
