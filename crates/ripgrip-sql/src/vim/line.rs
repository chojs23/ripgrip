//! The line at the bottom: searches, and the commands behind a `:`.

use std::ops::RangeInclusive;

use regex::{Captures, Regex, RegexBuilder};

use super::{
    text::{Class, class, start_of},
    *,
};

/// A text to find. It is no pattern, just like in the search of the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Search {
    pub text: String,
    pub whole_word: bool,
    pub any_case: bool,
    pub forward: bool,
}

impl Search {
    /// Big letters only count if there are any.
    pub fn new(text: &str, forward: bool) -> Self {
        let any_case = !text.contains(char::is_uppercase);
        Self { text: text.to_owned(), whole_word: false, any_case, forward }
    }

    /// For the names of SQL, big and small letters are the same.
    pub(super) fn word(text: &str, forward: bool) -> Self {
        let whole_word = text.starts_with(|letter| class(letter, false) == Class::Word);
        Self { text: text.to_owned(), whole_word, any_case: true, forward }
    }

    fn is_at(&self, text: &str, at: usize) -> bool {
        if self.text.is_empty() {
            return false;
        }
        let end = at + self.text.len();
        let Some(found) = text.get(at..end) else { return false };
        let is_same = if self.any_case { found.eq_ignore_ascii_case(&self.text) } else { found == self.text };
        let is_word = |letter: Option<char>| letter.is_some_and(|letter| class(letter, false) == Class::Word);
        let is_whole = || !is_word(text[..at].chars().next_back()) && !is_word(text[end..].chars().next());
        is_same && (!self.whole_word || is_whole())
    }

    /// Goes on at the other end of the text.
    pub(super) fn place(&self, text: &str, from: usize, forward: bool, count: usize) -> Option<usize> {
        let places: Vec<usize> = (0..text.len()).filter(|at| self.is_at(text, *at)).collect();
        let skipped = (count - 1).checked_rem(places.len())?;
        let index = if forward {
            places.partition_point(|place| *place <= from) + skipped
        } else {
            places.partition_point(|place| *place < from) + 2 * places.len() - 1 - skipped
        };
        Some(places[index % places.len()])
    }
}

/// What `:s` replaces, and with what.
#[derive(Debug, Clone)]
pub struct Substitution {
    pattern: Regex,
    with: String,
    everywhere: bool,
}

impl Vim {
    /// Does what the user has written into the line.
    pub(super) fn answer(&mut self, prompt: Prompt, line: &str, work: &mut Work) -> Next {
        let Prompt::Search { forward } = prompt else {
            let is_done = self.command(line.trim(), work);
            if matches!(self.mode, Mode::Visual(_)) {
                self.rest(self.head, work);
            }
            // `.` is not about these.
            self.has_changed = false;
            return done(is_done);
        };
        let search = match &work.memory.search {
            Some(last) if line.is_empty() => Search { forward, ..last.clone() },
            _ => Search::new(line, forward),
        };
        if search.text.is_empty() {
            return Next::Failed;
        }
        work.memory.search = Some(search.clone());
        let count = both(self.pending.operator.and_then(|(_, count)| count), self.pending.count);
        let motion = self.found(&search, self.head, forward, count.unwrap_or(1), work);
        self.go(Key::Letter('/'), motion, work)
    }

    fn command(&mut self, line: &str, work: &mut Work) -> bool {
        let (lines, name) = self.lines(line.trim_start_matches(':').trim_start(), work);
        // The editor asks before anything is lost, with and without the sign.
        let wish = match name.strip_suffix('!').filter(|name| !name.is_empty()).unwrap_or(name) {
            "" => {
                if let Some(lines) = lines {
                    self.marks.insert('\'', self.head);
                    self.rest(first_used(&work.text, start_of(&work.text, *lines.end())), work);
                }
                return true;
            }
            "w" | "write" | "up" | "update" => Wish::Save,
            "q" | "quit" | "clo" | "close" => Wish::Close,
            "wq" | "x" | "xit" | "exit" => Wish::SaveAndClose,
            "noh" | "nohl" | "nohls" | "nohlsearch" => Wish::HideFound,
            _ => {
                let line = line_of(&work.text, self.head);
                return match self.substitution(name, work) {
                    Some(Ok(())) => self.substitute(lines.unwrap_or(line..=line), work),
                    Some(Err(problem)) => {
                        work.wishes.push(Wish::Tell(problem));
                        false
                    }
                    None => {
                        work.wishes.push(Wish::Tell(Problem::UnknownCommand(name.to_owned())));
                        false
                    }
                };
            }
        };
        work.wishes.push(wish);
        true
    }

    /// The lines before the name of a command, such as `%` or `.,+3`.
    fn lines<'a>(&self, line: &'a str, work: &Work) -> (Option<RangeInclusive<usize>>, &'a str) {
        let last = line_of(&work.text, work.text.len());
        if let Some(rest) = line.strip_prefix('%') {
            return (Some(0..=last), rest.trim_start());
        }
        let (Some(first), rest) = self.address(line, work) else { return (None, line) };
        let (second, rest) = match rest.strip_prefix(',') {
            Some(rest) => self.address(rest, work),
            None => (None, rest),
        };
        let [first, second] = [first, second.unwrap_or(first)].map(|line| line.min(last));
        (Some(first.min(second)..=first.max(second)), rest)
    }

    fn address<'a>(&self, line: &'a str, work: &Work) -> (Option<usize>, &'a str) {
        let text = &*work.text;
        let number = |line: &'a str| {
            let digits = line.len() - line.trim_start_matches(|letter: char| letter.is_ascii_digit()).len();
            (line[..digits].parse::<usize>().ok(), &line[digits..])
        };
        let mut letters = line.trim_start().chars();
        let (mut found, mut rest) = match letters.next() {
            Some('.') => (Some(line_of(text, self.head)), letters.as_str()),
            Some('$') => (Some(line_of(text, text.len())), letters.as_str()),
            Some('\'') => {
                let place = letters.next().and_then(|name| self.mark(name, text));
                (place.map(|place| line_of(text, place)), letters.as_str())
            }
            Some('0'..='9') => {
                let (line, rest) = number(line.trim_start());
                (line.map(|line| line.saturating_sub(1)), rest)
            }
            Some('+' | '-') => (Some(line_of(text, self.head)), line.trim_start()),
            _ => (None, line),
        };
        while let Some(sign @ ('+' | '-')) = rest.chars().next() {
            let (by, left) = number(&rest[1..]);
            let by = by.unwrap_or(1);
            found = found.map(|line| if sign == '+' { line.saturating_add(by) } else { line.saturating_sub(by) });
            rest = left;
        }
        (found, rest.trim_start())
    }

    /// Reads `s/one/other/g` into the memory. `None` if it is another command.
    fn substitution(&self, command: &str, work: &mut Work) -> Option<Result<(), Problem>> {
        let rest = command.strip_prefix("substitute").or_else(|| command.strip_prefix('s'))?;
        let Some(sign) = rest.chars().next() else {
            return work.memory.substitution.is_some().then_some(Ok(()));
        };
        if sign.is_alphanumeric() || sign.is_whitespace() || "\\\"|".contains(sign) {
            return None;
        }
        let mut parts = vec![String::new()];
        let mut letters = rest[sign.len_utf8()..].chars();
        while let Some(letter) = letters.next() {
            match letter {
                '\\' => match letters.next() {
                    Some(next) if next == sign => parts.last_mut()?.push(sign),
                    next => {
                        parts.last_mut()?.push('\\');
                        parts.last_mut()?.extend(next);
                    }
                },
                letter if letter == sign && parts.len() < 3 => parts.push(String::new()),
                letter => parts.last_mut()?.push(letter),
            }
        }
        parts.resize(3, String::new());
        let [pattern, with, flags] = parts.try_into().ok()?;
        if !flags.trim().chars().all(|flag| "giI&".contains(flag)) {
            return None;
        }
        let last = work.memory.substitution.as_ref().map(|last| last.pattern.clone());
        let pattern = match (pattern.is_empty(), last, &work.memory.search) {
            (true, Some(last), _) => last,
            (true, None, Some(search)) => Regex::new(&regex::escape(&search.text)).ok()?,
            _ => match compiled(&pattern, flags.contains('i')) {
                Some(pattern) => pattern,
                None => return Some(Err(Problem::BadPattern(pattern))),
            },
        };
        work.memory.substitution = Some(Substitution { pattern, with, everywhere: flags.contains('g') });
        Some(Ok(()))
    }

    fn substitute(&mut self, lines: RangeInclusive<usize>, work: &mut Work) -> bool {
        let Some(Substitution { pattern, with, everywhere }) = work.memory.substitution.clone() else { return false };
        if work.view.read_only {
            return false;
        }
        let start = start_of(&work.text, *lines.start());
        let end = line_end(&work.text, start_of(&work.text, *lines.end()));
        let mut last = None;
        let limit = if everywhere { 0 } else { 1 };
        let mut replace = |part: &str, before: usize| {
            let changed = pattern.replacen(part, limit, |found: &Captures| expanded(&with, found)).into_owned();
            if pattern.is_match(part) {
                last = Some(before + changed.len());
            }
            changed
        };
        // A pattern can only go over the end of a line if it says so.
        let changed = if pattern.as_str().contains("\\n") {
            replace(&work.text[start..end], 0)
        } else {
            let mut changed = String::new();
            for (index, line) in work.text[start..end].split('\n').enumerate() {
                if index > 0 {
                    changed.push('\n');
                }
                let line = replace(line, changed.len());
                changed.push_str(&line);
            }
            changed
        };
        let Some(last) = last else {
            work.wishes.push(Wish::Tell(Problem::NotFound(pattern.as_str().to_owned())));
            return false;
        };
        self.marks.insert('\'', self.head);
        self.replace(start..end, &changed, work);
        self.rest(first_used(&work.text, start + last), work);
        true
    }
}

/// Reads a pattern of Vim. Most of its signs only have a meaning behind a backslash.
fn compiled(pattern: &str, any_case: bool) -> Option<Regex> {
    let (mut out, mut any_case, mut is_magic) = (String::new(), any_case, false);
    let mut letters = pattern.chars().peekable();
    while let Some(letter) = letters.next() {
        let (letter, is_escaped) = match letter {
            '\\' => (letters.next()?, true),
            letter => (letter, false),
        };
        let is_start = out.is_empty() || out.ends_with(['(', '|']);
        match letter {
            'v' if is_escaped => is_magic = true,
            'c' if is_escaped => any_case = true,
            'C' if is_escaped => any_case = false,
            'n' if is_escaped => out.push_str("\\n"),
            't' if is_escaped => out.push_str("\\t"),
            's' if is_escaped => out.push_str("[ \\t]"),
            'S' if is_escaped => out.push_str("[^ \\t]"),
            'a' if is_escaped => out.push_str("[A-Za-z]"),
            'l' if is_escaped => out.push_str("[a-z]"),
            'u' if is_escaped => out.push_str("[A-Z]"),
            'd' | 'D' | 'w' | 'W' if is_escaped => out.extend(['\\', letter]),
            letter if is_escaped && letter.is_alphanumeric() => return None,
            '(' | ')' | '|' | '+' | '?' | '=' | '<' | '>' | '{' if is_escaped != is_magic => match letter {
                '=' => out.push('?'),
                '<' | '>' => out.push_str("\\b"),
                '{' => {
                    let inside: String = letters.by_ref().take_while(|letter| *letter != '}').collect();
                    let inside = inside.trim_end_matches('\\');
                    let (inside, lazy) = inside.strip_prefix('-').map_or((inside, ""), |inside| (inside, "?"));
                    let inside = if inside.starts_with(',') { format!("0{inside}") } else { inside.to_owned() };
                    out.push_str(&if inside.is_empty() { format!("*{lazy}") } else { format!("{{{inside}}}{lazy}") });
                }
                letter => out.push(letter),
            },
            '*' if !is_escaped && !is_start => out.push('*'),
            '.' if !is_escaped => out.push('.'),
            '^' if !is_escaped && is_start => out.push('^'),
            '$' if !is_escaped && matches!(letters.clone().collect::<String>().as_str(), "" | "\\)" | "\\|") => {
                out.push('$');
            }
            '[' if !is_escaped && letters.clone().skip(1).any(|letter| letter == ']') => {
                out.push('[');
                let mut is_first = true;
                while let Some(letter) = letters.next() {
                    match letter {
                        ']' if !is_first => break,
                        '^' if is_first && out.ends_with('[') => {
                            out.push('^');
                            continue;
                        }
                        '\\' => out.extend(['\\', letters.next()?]),
                        '[' | ']' | '&' | '~' => out.extend(['\\', letter]),
                        letter => out.push(letter),
                    }
                    is_first = false;
                }
                out.push(']');
            }
            letter => out.push_str(&regex::escape(letter.encode_utf8(&mut [0; 4]))),
        }
    }
    RegexBuilder::new(&out).case_insensitive(any_case).multi_line(true).build().ok()
}

/// Puts what was found into the new text.
fn expanded(with: &str, found: &Captures) -> String {
    let mut out = String::new();
    let mut change: Option<fn(&str) -> String> = None;
    let mut letters = with.chars();
    while let Some(letter) = letters.next() {
        let part = match letter {
            '&' => found[0].to_owned(),
            '\\' => match letters.next() {
                Some(digit @ '0'..='9') => {
                    found.get(digit as usize - '0' as usize).map_or_else(String::new, |found| found.as_str().to_owned())
                }
                Some('n' | 'r') => "\n".to_owned(),
                Some('t') => "\t".to_owned(),
                Some('U') => {
                    change = Some(|text| text.to_uppercase());
                    continue;
                }
                Some('L') => {
                    change = Some(|text| text.to_lowercase());
                    continue;
                }
                Some('e' | 'E') => {
                    change = None;
                    continue;
                }
                next => next.map(String::from).unwrap_or_default(),
            },
            letter => letter.to_string(),
        };
        out.push_str(&change.map_or(part.clone(), |change| change(&part)));
    }
    out
}
