//! Hides values, but keeps what they look like: `Kim, 010-1234` can become `Qor, 583-9071`.

use std::{
    collections::{HashMap, HashSet},
    hash::{BuildHasher, RandomState},
};

/// After so many tries, there is hardly anything left for such a short text, and two can become the same.
const MOST_TRIES: usize = 100;

const SYLLABLES: &str = "가나다라마바사아자차카타파하고노도로모보소오조호구누두루무부수우주";

/// Replaces texts. The same text always gets the same replacement, and others get another one, as a column can be
/// unique.
///
/// The hasher has a new secret each time, so nobody can find a text again by trying likely ones.
#[derive(Default)]
pub(super) struct Mask {
    secret: RandomState,
    known: HashMap<String, String>,
    used: HashSet<String>,
}

impl Mask {
    /// `most` is how many characters the column takes.
    pub fn hide(&mut self, text: &str, most: Option<usize>) -> String {
        if let Some(known) = self.known.get(text) {
            return known.clone();
        }
        // Nobody has an address at `example.com`, so no test can send a real person a mail.
        let address = text.split_once('@').filter(|(name, host)| !name.is_empty() && host.contains('.'));
        let address = address.map(|(name, _)| (name, "@example.com"));
        let fits = |(name, host): &(&str, &str)| most.is_none_or(|most| name.chars().count() + host.len() <= most);
        let (name, host) = address.filter(fits).unwrap_or((text, ""));
        let mut tries = (0..MOST_TRIES).map(|attempt| format!("{}{host}", self.scramble(name, attempt)));
        let first = tries.next().unwrap_or_default();
        let hidden = match self.used.contains(&first) || first == text {
            true => tries.find(|hidden| !self.used.contains(hidden) && hidden != text).unwrap_or(first),
            false => first,
        };
        self.used.insert(hidden.clone());
        self.known.insert(text.to_owned(), hidden.clone());
        hidden
    }

    fn scramble(&self, text: &str, attempt: usize) -> String {
        let other = |(index, letter): (usize, char)| {
            let number = self.secret.hash_one((text, attempt, index)) as usize;
            let one_of = |first: u8, count: usize| char::from(first + (number % count) as u8);
            match letter {
                '0'..='9' => one_of(b'0', 10),
                '가'..='힣' => SYLLABLES.chars().nth(number % SYLLABLES.chars().count()).unwrap_or(letter),
                _ if letter.is_uppercase() => one_of(b'A', 26),
                _ if letter.is_alphabetic() => one_of(b'a', 26),
                _ => letter,
            }
        };
        text.chars().enumerate().map(other).collect()
    }
}

/// Guesses by the names whether a column tells something about a person.
pub(super) fn is_personal(table: &str, column: &str) -> bool {
    const ALWAYS: [&str; 16] = [
        "email",
        "phone",
        "mobile",
        "passw",
        "secret",
        "token",
        "address",
        "street",
        "birth",
        "ssn",
        "passport",
        "iban",
        "cardnumber",
        "firstname",
        "lastname",
        "fullname",
    ];
    let column = plain(column);
    let is_name = matches!(column.as_str(), "name" | "nickname" | "username" | "displayname" | "realname");
    ALWAYS.iter().any(|part| column.contains(part)) || is_name && is_about_people(table)
}

/// Guesses by its name whether each row of a table is a person.
pub(crate) fn is_about_people(table: &str) -> bool {
    const PEOPLE: [&str; 11] = [
        "user", "customer", "member", "person", "people", "employee", "contact", "patient", "student", "client",
        "guest",
    ];
    let table = plain(table);
    PEOPLE.iter().any(|part| table.contains(part))
}

fn plain(name: &str) -> String {
    name.to_lowercase().replace(['_', '-', ' '], "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_texts_keep_their_look() {
        let mut mask = Mask::default();
        let phone = mask.hide("010-1234-5678", None);
        let shape = |text: &str| text.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect::<String>();
        assert_eq!(shape(&phone), "000-0000-0000");
        assert_ne!(phone, "010-1234-5678");
        assert_eq!(mask.hide("010-1234-5678", None), phone);

        let mail = mask.hide("ada.love@shop.test", Some(40));
        assert!(mail.ends_with("@example.com") && mail.chars().nth(3) == Some('.'), "{mail}");
        let short = mask.hide("ada@a.io", Some(8));
        assert_eq!((short.len(), short.find('@')), (8, Some(3)), "{short}");
        assert_eq!(mask.hide("김철수", None).chars().count(), 3);

        let codes: HashSet<_> = (0..90).map(|code| mask.hide(&format!("x{code:02}"), None)).collect();
        assert_eq!(codes.len(), 90);
    }
}
