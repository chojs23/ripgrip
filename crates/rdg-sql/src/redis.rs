//! The commands of Redis. They are no SQL, but a console asks the same questions about them.
//!
//! The text is read like `redis-cli` reads it: a line is a command, and spaces separate its
//! arguments. Unlike there, an argument in quotes can have several lines, as scripts for
//! `EVAL` and JSON documents often do.

use std::ops::Range;

use crate::{Dialect, Token, TokenKind, Warning, redis_commands::COMMANDS, split, split::Cut};

/// What running a command does to the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// It changes nothing, so it may run on servers that must not change, and run again.
    Reads,
    /// It only changes the state of this connection.
    Connection,
    Writes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RedisCommand {
    /// In upper case, with the subcommand: `CONFIG GET`.
    pub name: &'static str,
    /// What follows the name, in the notation of a manual.
    pub arguments: &'static str,
    pub effect: Effect,
}

/// Why a command cannot be taken apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadArgument {
    pub offset: usize,
    pub message: &'static str,
}

/// Finds a command by its first words. Modules have more of them than this list.
pub fn redis_command<'a>(words: impl IntoIterator<Item = &'a str>) -> Option<&'static RedisCommand> {
    let words: Vec<String> = words.into_iter().take(2).map(str::to_ascii_uppercase).collect();
    let find = |name: &str| COMMANDS.binary_search_by(|command| command.name.cmp(name)).ok().map(|at| &COMMANDS[at]);
    find(&words.join(" ")).or_else(|| find(words.first()?))
}

pub(crate) fn tokenize(text: &str) -> Vec<Token> {
    Tokens::new(text, 0).collect()
}

/// The tokens from the start of a line on.
pub(crate) struct Tokens<'a> {
    text: &'a str,
    start: usize,
    /// The first word of this line.
    first: Range<usize>,
    /// How many of them the line has so far.
    words: usize,
}

impl<'a> Tokens<'a> {
    pub(crate) fn new(text: &'a str, start: usize) -> Self {
        Self { text, start, first: start..start, words: 0 }
    }
}

impl Iterator for Tokens<'_> {
    type Item = Token;

    fn next(&mut self) -> Option<Token> {
        let (text, start) = (self.text, self.start);
        let rest = &text[start..];
        let (kind, length) = if rest.is_empty() {
            return None;
        } else if rest.starts_with(|c: char| c.is_ascii_whitespace()) {
            let length = rest.find(|c: char| !c.is_ascii_whitespace()).unwrap_or(rest.len());
            if rest[..length].contains('\n') {
                self.words = 0;
            }
            (TokenKind::Whitespace, length)
        } else if self.words == 0 && rest.starts_with('#') {
            (TokenKind::Comment, rest.find('\n').unwrap_or(rest.len()))
        } else {
            let length = word_length(rest);
            let word = &rest[..length];
            self.words += 1;
            if self.words == 1 {
                self.first = start..start + length;
            }
            let has_subcommand =
                || redis_command([&text[self.first.clone()], word]).is_some_and(|c| c.name.contains(' '));
            let kind = match word {
                _ if self.words == 1 || self.words == 2 && has_subcommand() => TokenKind::Keyword,
                _ if word.contains(['"', '\'']) => TokenKind::String,
                _ if word.starts_with(|c: char| c.is_ascii_digit() || c == '-') && word.parse::<f64>().is_ok() => {
                    TokenKind::Number
                }
                _ => TokenKind::Ident,
            };
            (kind, length)
        };
        self.start = start + length;
        Some(Token { kind, start, end: self.start })
    }
}

/// Up to the next space that is not in quotes.
fn word_length(text: &str) -> usize {
    let bytes = text.as_bytes();
    let (mut at, mut quote) = (0, None);
    while let Some(&byte) = bytes.get(at) {
        match quote {
            None if byte.is_ascii_whitespace() => return at,
            None if matches!(byte, b'"' | b'\'') => quote = Some(byte),
            Some(b'"') if byte == b'\\' => at += 1,
            // Single quotes only know this one escape.
            Some(b'\'') if bytes[at..].starts_with(b"\\'") => at += 1,
            Some(open) if byte == open => quote = None,
            _ => {}
        }
        at += 1;
    }
    bytes.len()
}

/// The next command, from the start of a line on.
pub(crate) fn cut(text: &str, start: usize) -> Cut {
    let mut command: Option<Range<usize>> = None;
    for token in Tokens::new(text, start) {
        match (token.kind, &mut command) {
            (TokenKind::Whitespace, Some(_)) => {
                if let Some(line_break) = text[token.range()].find('\n') {
                    return Cut { statement: command, end: token.start + line_break + 1, is_open: false };
                }
            }
            (TokenKind::Whitespace | TokenKind::Comment, _) => {}
            (_, Some(command)) => command.end = token.end,
            (_, None) => command = Some(token.range()),
        }
    }
    Cut { statement: command, end: text.len(), is_open: true }
}

/// The arguments of one command, its name included. They are bytes, as a key or a value can
/// hold any.
pub fn redis_arguments(command: &str) -> Result<Vec<Vec<u8>>, BadArgument> {
    let words = tokenize(command).into_iter().filter(|token| !token.is_trivia());
    words.map(|token| argument(command, token.range())).collect()
}

fn argument(command: &str, range: Range<usize>) -> Result<Vec<u8>, BadArgument> {
    let word = &command.as_bytes()[range.clone()];
    let bad = |at, message| BadArgument { offset: range.start + at, message };
    let mut argument = Vec::with_capacity(word.len());
    // The quote that is open, and where it is.
    let (mut at, mut quote) = (0, None);
    while at < word.len() {
        let (length, byte) = match (quote, &word[at..]) {
            (None, [open @ (b'"' | b'\''), ..]) => {
                quote = Some((*open, at));
                at += 1;
                continue;
            }
            (Some((open, _)), [close, rest @ ..]) if open == *close => {
                let is_end = rest.is_empty();
                return if is_end { Ok(argument) } else { Err(bad(at + 1, "A space has to follow a closing quote")) };
            }
            (Some((b'"', _)), [b'\\', b'x', digits @ ..]) if hex(digits).is_some() => (4, hex(digits).unwrap_or(0)),
            (Some((b'"', _)), [b'\\', escaped, ..]) => {
                let byte = match escaped {
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    b'b' => 0x08,
                    b'a' => 0x07,
                    other => *other,
                };
                (2, byte)
            }
            (Some((b'\'', _)), [b'\\', b'\'', ..]) => (2, b'\''),
            _ => (1, word[at]),
        };
        argument.push(byte);
        at += length;
    }
    match quote {
        Some((_, open)) => Err(bad(open, "This quote is not closed")),
        None => Ok(argument),
    }
}

/// The byte that starts with these two digits.
fn hex(digits: &[u8]) -> Option<u8> {
    let digit = |index: usize| digits.get(index).and_then(|digit| char::from(*digit).to_digit(16));
    u8::try_from(digit(0)? * 16 + digit(1)?).ok()
}

/// Writes an argument so that [`redis_arguments`] reads the same bytes again.
pub fn redis_quote(argument: &[u8]) -> String {
    let is_plain = |byte: &u8| byte.is_ascii_alphanumeric() || b"_-:./$@*+,=<>~%".contains(byte);
    if !argument.is_empty() && argument.iter().all(is_plain) {
        return argument.iter().copied().map(char::from).collect();
    }
    let mut out = String::from('"');
    for chunk in argument.utf8_chunks() {
        for character in chunk.valid().chars() {
            match character {
                '"' | '\\' => out.extend(['\\', character]),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                _ if character.is_ascii_control() => out.push_str(&format!("\\x{:02x}", u32::from(character))),
                _ => out.push(character),
            }
        }
        chunk.invalid().iter().for_each(|byte| out.push_str(&format!("\\x{byte:02x}")));
    }
    out.push('"');
    out
}

/// Commands that lose data, or keep everybody else waiting.
pub(crate) fn inspect(text: &str) -> Vec<Warning> {
    let commands = split(text, Dialect::Redis).into_iter().filter_map(|command| {
        let sql = &text[command.range.clone()];
        let name = sql.split_ascii_whitespace().next()?.to_ascii_uppercase();
        let message = match name.as_str() {
            "FLUSHALL" => "Deletes every key in all databases of the server.",
            "FLUSHDB" => "Deletes every key in this database.",
            "KEYS" => "The server does nothing else until it has looked at every key. SCAN does it in small steps.",
            "SHUTDOWN" => "Stops the server.",
            _ => return None,
        };
        let range = command.range.start..command.range.start + name.len();
        Some(Warning { range, message: message.to_owned(), is_risky: true, fix: None })
    });
    commands.collect()
}
