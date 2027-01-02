//! Reads a statement word by word, for what only needs a part of it.

use ripgrip_sql::{Token, TokenKind, tokenize, unquote};

use crate::{Engine, risks::TableName};

#[derive(Clone)]
pub(crate) struct Words<'a> {
    pub sql: &'a str,
    /// Without blanks and comments.
    pub tokens: Vec<Token>,
    /// The next one.
    pub at: usize,
    pub engine: Engine,
}

impl<'a> Words<'a> {
    pub fn new(engine: Engine, sql: &'a str) -> Self {
        let tokens = tokenize(sql, engine.dialect()).into_iter().filter(|token| !token.is_trivia()).collect();
        Self { sql, tokens, at: 0, engine }
    }

    pub fn word(&self, index: usize) -> &'a str {
        self.tokens.get(index).map_or("", |token| &self.sql[token.range()])
    }

    pub fn is_at(&self, start: usize, words: &str) -> bool {
        words.split(' ').enumerate().all(|(index, word)| self.word(start + index).eq_ignore_ascii_case(word))
    }

    pub fn take(&mut self, words: &str) -> bool {
        let is_next = self.is_at(self.at, words);
        if is_next {
            self.at += words.split(' ').count();
        }
        is_next
    }

    /// Takes whichever of these come next, in any order.
    pub fn skip(&mut self, any: &[&str]) {
        while any.iter().any(|words| self.take(words)) {}
    }

    /// Whether these words are somewhere in the rest.
    pub fn has(&self, words: &str) -> bool {
        (self.at..self.tokens.len()).any(|start| self.is_at(start, words))
    }

    pub fn name(&mut self) -> Option<String> {
        let token = self.tokens.get(self.at)?;
        let text = &self.sql[token.range()];
        let name = match token.kind {
            TokenKind::QuotedIdent => unquote(text),
            // Many names are also words of some statement. `#` starts a temporary table of SQL Server.
            TokenKind::Ident | TokenKind::Keyword if self.engine.is_postgres_like() => text.to_lowercase(),
            TokenKind::Ident | TokenKind::Keyword if self.engine == Engine::Oracle => text.to_uppercase(),
            TokenKind::Ident | TokenKind::Keyword => text.to_owned(),
            _ => return None,
        };
        self.at += 1;
        Some(name)
    }

    pub fn table(&mut self) -> Option<TableName> {
        let mut path = vec![self.name()?];
        while self.take(".") {
            path.push(self.name()?);
        }
        Some(TableName(path))
    }

    /// `a, b.c, d`
    pub fn tables(&mut self) -> Vec<TableName> {
        let mut tables = Vec::new();
        while let Some(table) = self.table() {
            tables.push(table);
            self.take("*");
            if !self.take(",") {
                break;
            }
            self.take("ONLY");
        }
        tables
    }

    /// The rest, taken apart at the commas that are not in parentheses.
    pub fn parts(self) -> Vec<Words<'a>> {
        let (mut depth, mut start, mut parts) = (0_usize, self.at, Vec::new());
        for index in self.at..=self.tokens.len() {
            match self.word(index) {
                "(" => depth += 1,
                ")" => depth = depth.saturating_sub(1),
                "," if depth == 0 => {}
                "" => {}
                _ => continue,
            }
            if index == self.tokens.len() || self.word(index) == "," && depth == 0 {
                parts.push(Words { tokens: self.tokens[start..index].to_vec(), at: 0, ..self.clone() });
                start = index + 1;
            }
        }
        parts
    }

    /// The SQL up to one of these words, or up to the end.
    pub fn until(&self, ends: &[&str]) -> &'a str {
        let is_end = |index: &usize| ends.iter().any(|end| self.is_at(*index, end));
        let end = (self.at..self.tokens.len()).find(is_end).unwrap_or(self.tokens.len());
        match self.tokens.get(self.at..end) {
            Some([first, .., last]) => &self.sql[first.start..last.end],
            Some([only]) => &self.sql[only.range()],
            _ => "",
        }
    }

    pub fn is_done(&self) -> bool {
        self.at >= self.tokens.len()
    }

    /// The place behind the parenthesis that closes the one at `open`, or the next word if there is none.
    fn closed(&self, open: usize) -> usize {
        let mut depth = 0_usize;
        for index in open..self.tokens.len() {
            match self.word(index) {
                "(" => depth += 1,
                ")" => depth = depth.saturating_sub(1),
                _ => {}
            }
            if depth == 0 {
                return index + 1;
            }
        }
        self.tokens.len()
    }

    /// The SQL of some words.
    pub fn text(&self, words: std::ops::Range<usize>) -> &'a str {
        match self.tokens.get(words) {
            Some([first, .., last]) => &self.sql[first.start..last.end],
            Some([only]) => &self.sql[only.range()],
            _ => "",
        }
    }

    pub fn rest(&self) -> &'a str {
        self.text(self.at..self.tokens.len())
    }

    /// Takes everything in front of the first of these words, but for those in parentheses.
    pub fn take_until(&mut self, ends: &[&str]) -> &'a str {
        let start = self.at;
        while !self.is_done() && !ends.iter().any(|end| self.is_at(self.at, end)) {
            self.at = self.closed(self.at);
        }
        self.text(start..self.at)
    }

    /// Takes a pair of parentheses with what is in them, if one comes next.
    pub fn take_group(&mut self) -> Option<&'a str> {
        if self.word(self.at) != "(" {
            return None;
        }
        let start = self.at;
        self.at = self.closed(start);
        Some(self.text(start..self.at))
    }

    /// What is in the brackets here. The closing one can be missing, as long as the user still writes.
    pub fn take_inside(&mut self) -> Option<&'a str> {
        let group = self.take_group()?;
        let inside = group.strip_prefix('(').unwrap_or(group);
        Some(inside.strip_suffix(')').unwrap_or(inside))
    }

    /// The schema, if there is one, and the name.
    pub fn path(&mut self) -> Option<(Option<String>, String)> {
        let mut path = self.table()?.0;
        let name = path.pop()?;
        Some((path.pop(), name))
    }
}
