//! What can be written at a place in the body of a routine.

use std::ops::Range;

use ripgrip_sql::{
    Dialect, TYPES, TokenKind, end_of_quotes,
    routine::{Routine, Variable, VariableKind},
    tokenize, unquote,
};

use super::{
    Candidate, CandidateKind, Case, Completion, Template, Wishes, best, columns, complete_with, named, templates, words,
};
use crate::{Catalog, Engine, code::routine_at};

/// Stands for the word at the caret, so that the steps around it keep their shape.
const WORD: &str = "caret_";

/// `None` if the caret is not in a body.
pub(super) fn complete(
    catalog: Option<&Catalog>,
    wishes: Wishes,
    engine: Engine,
    text: &str,
    offset: usize,
) -> Option<Completion> {
    let body = routine_at(text, offset, engine)?.body.clone();
    if offset < body.start || body.end < offset {
        return None;
    }
    let dialect = engine.dialect();
    let before: Vec<_> = tokenize(&text[body.start..offset], dialect);
    let last = before.last().map(|token| (token.kind, body.start + token.start..offset));
    let prefix = match last {
        Some((TokenKind::QuotedIdent, range)) => range.start..end_of_quotes(text, range.start, offset),
        Some((TokenKind::Ident | TokenKind::Keyword, range)) => range,
        Some((TokenKind::Comment | TokenKind::Number, range)) => return Some(nothing(range.end)),
        Some((TokenKind::String, range)) if !text[..range.end].ends_with(['\'', '$']) || range.len() < 2 => {
            return Some(nothing(offset));
        }
        _ => offset..offset,
    };
    let whole = format!("{}{WORD}{}", &text[..prefix.start], &text[prefix.end..]);
    let routine = routine_at(&whole, prefix.start, engine)?;
    let words: Vec<&str> = before
        .iter()
        .filter(|token| !token.is_trivia() && body.start + token.start < prefix.start)
        .map(|token| &text[body.start + token.start..body.start + token.end])
        .collect();
    let caret = Caret { engine, wishes, text, routine: &routine, before: &words, prefix, case: Case::Lower };
    let caret = Caret { case: Case::of(text, &caret.prefix, engine), ..caret };
    Some(caret.complete(catalog, &whole))
}

fn nothing(offset: usize) -> Completion {
    Completion { replace: offset..offset, candidates: Vec::new(), letters: 1 }
}

struct Caret<'a> {
    engine: Engine,
    wishes: Wishes<'a>,
    text: &'a str,
    routine: &'a Routine,
    /// The words of the body in front of the one at the caret.
    before: &'a [&'a str],
    prefix: Range<usize>,
    case: Case,
}

impl Caret<'_> {
    fn complete(&self, catalog: Option<&Catalog>, whole: &str) -> Completion {
        let at = self.prefix.start;
        if let [.., row, "."] = self.before
            && let Some(found) = self.members(catalog, &unquote(row))
        {
            return self.ranked(found, 0);
        }
        // Somebody gives a name to something new here.
        if self.routine.variables.iter().any(|own| own.place.as_ref().is_some_and(|place| place.start == at)) {
            return nothing(self.prefix.end);
        }
        if self.routine.is_mention(at) && !self.starts_step() {
            return self.ranked(self.variables(), 0);
        }
        let piece = self.routine.piece_at(at).filter(|piece| at + WORD.len() <= piece.range.end);
        match piece {
            Some(piece) if !(self.starts_step() && self.routine.is_mention(at)) => {
                // An expression is read as the columns of a query, which is what it is for the server.
                let front = if piece.is_expression { self.case.write("SELECT ") } else { String::new() };
                let (start, end) = (piece.range.start, piece.range.end);
                let sql = format!(
                    "{front}{}{}{}",
                    &whole[start..at],
                    &self.text[self.prefix.clone()],
                    &whole[at + WORD.len()..end]
                );
                let caret = front.len() + self.prefix.end - start;
                let mut completion = complete_with(catalog, self.wishes, self.engine, &sql, caret, self.variables());
                let moved = |offset: usize| (offset + start).saturating_sub(front.len()).max(start);
                completion.replace = moved(completion.replace.start)..moved(completion.replace.end);
                for start in completion.candidates.iter_mut().filter_map(|candidate| candidate.start.as_mut()) {
                    *start = moved(*start);
                }
                completion
            }
            _ => self.ranked(self.next_words(self.wishes.templates), 1),
        }
    }

    fn ranked(&self, found: Vec<Candidate>, letters: usize) -> Completion {
        let typed = unquote(&self.text[self.prefix.clone()]);
        let candidates = best(found, typed.trim_start_matches(['"', '`']), self.wishes.names.match_case);
        Completion { replace: self.prefix.clone(), candidates, letters }
    }

    fn known(&self) -> impl Iterator<Item = &Variable> {
        self.routine.variables.iter().filter(|own| own.scope.contains(&self.prefix.start))
    }

    /// The closest ones come first.
    fn variables(&self) -> Vec<Candidate> {
        let mut known: Vec<&Variable> = self.known().filter(|own| own.kind != VariableKind::Label).collect();
        known.sort_by_key(|own| (own.kind == VariableKind::Given, own.scope.len()));
        let candidate = |own: &Variable| {
            let name = if own.kind == VariableKind::Given { self.case.write(&own.name) } else { own.name.clone() };
            let insert =
                if own.kind == VariableKind::Given { name.clone() } else { super::identifier(self.engine, &name) };
            Candidate::new(name, insert, CandidateKind::Variable).detail(&own.type_name)
        };
        known.into_iter().map(candidate).collect()
    }

    /// The columns of a row, or the variables that belong to a name.
    fn members(&self, catalog: Option<&Catalog>, name: &str) -> Option<Vec<Candidate>> {
        let own = &self.routine.variables[self.routine.variable(name, self.prefix.start)?];
        if let Some((schema, table)) = &own.row_of {
            let (_, table) = catalog?.table(schema.as_deref(), table)?;
            return Some(columns(self.engine, table).collect());
        }
        let of_label = |variable: &&Variable| {
            let is_of_head = matches!(variable.kind, VariableKind::Parameter | VariableKind::Output);
            variable.place.is_some() && is_of_head == (own.scope == self.routine.body)
        };
        let named = |own: &Variable| named(self.engine, &own.name, CandidateKind::Variable, &own.type_name);
        (own.kind == VariableKind::Label).then(|| self.known().filter(of_label).map(named).collect())
    }

    fn is_last(&self, words: &[&str]) -> bool {
        self.before.last().is_some_and(|last| words.iter().any(|word| word.eq_ignore_ascii_case(last)))
    }

    /// Whether a new step comes here.
    fn starts_step(&self) -> bool {
        let is_label = matches!(self.before, [.., ">", ">"]);
        self.before.is_empty() || is_label || self.is_last(&[";", "BEGIN", "THEN", "ELSE", "LOOP", "DO", "REPEAT"])
    }

    /// The start of a step, or how one goes on that is no SQL.
    fn next_words(&self, own: &[Template]) -> Vec<Candidate> {
        let is_mysql = self.engine == Engine::Mysql;
        let is_postgres = self.engine.is_postgres_like();
        let next: &[&str] = match () {
            () if self.starts_step() => return self.steps(own),
            () if self.is_last(&["END"]) && is_mysql => &["IF", "LOOP", "CASE", "WHILE", "REPEAT"],
            () if self.is_last(&["END"]) => &["IF", "LOOP", "CASE"],
            () if self.is_last(&["RAISE"]) => &["EXCEPTION", "NOTICE", "WARNING", "INFO", "LOG", "DEBUG"],
            () if self.is_last(&["RETURN"]) && is_postgres => &["NEXT", "QUERY"],
            () if self.is_last(&["EXCEPTION"]) => &["WHEN"],
            () if self.is_last(&["GET"]) => &["DIAGNOSTICS"],
            () if self.is_last(&["WHEN"]) => &["OTHERS", "UNIQUE_VIOLATION", "NO_DATA_FOUND", "FOREIGN_KEY_VIOLATION"],
            () if self.is_last(&["EXIT", "CONTINUE", "LEAVE", "ITERATE"]) => {
                let mut found = self.labels();
                found.extend(words(if is_postgres { &["WHEN"] } else { &[] }, self.case));
                return found;
            }
            () if self.names_type() => {
                let small = |name: &&str| Candidate::new(*name, *name, CandidateKind::Keyword);
                return TYPES.iter().map(small).collect();
            }
            () => &["THEN", "LOOP", "DO", "INTO", "USING", "WHEN", "END", "ELSE", "BEGIN"],
        };
        words(next, self.case).collect()
    }

    fn labels(&self) -> Vec<Candidate> {
        let is_function = |own: &&Variable| own.scope == self.routine.body;
        let labels = self.known().filter(|own| own.kind == VariableKind::Label && !is_function(own));
        labels.map(|own| named(self.engine, &own.name, CandidateKind::Variable, "")).collect()
    }

    /// Whether the word at the caret is the type of a new variable.
    fn names_type(&self) -> bool {
        let at = self.prefix.start;
        let mut places = self.routine.variables.iter().filter_map(|own| own.place.as_ref());
        places.any(|place| place.end <= at && self.text[place.end..at].trim().is_empty())
    }

    fn steps(&self, own: &[Template]) -> Vec<Candidate> {
        let (shapes, starts): (&[(&str, &str)], &[&str]) = match self.engine.dialect() {
            Dialect::Postgres => (POSTGRES, &["PERFORM", "EXECUTE", "RETURN QUERY", "RETURN NEXT", "EXIT", "CONTINUE"]),
            Dialect::Redshift => (POSTGRES, &["EXECUTE", "CALL", "EXIT", "CONTINUE"]),
            Dialect::Mysql => (MYSQL, &["SET", "CALL", "DECLARE", "LEAVE", "ITERATE", "OPEN", "FETCH", "CLOSE"]),
            _ => (&[], &[]),
        };
        let mut found = self.variables();
        found.retain(|variable| !variable.detail.is_empty() || variable.label.eq_ignore_ascii_case("new"));
        found.extend(words(&["SELECT", "INSERT INTO", "UPDATE", "DELETE FROM", "WITH"], self.case));
        found.extend(shapes.iter().map(|(name, shape)| {
            let shown = Candidate::new(self.case.write(name), "", CandidateKind::Keyword);
            Candidate {
                label: shown.label,
                kind: CandidateKind::Keyword,
                ..templates::shape(name, &self.case.around(shape))
            }
        }));
        found.extend(words(starts, self.case));
        found.extend(words(&["RETURN", "END", "ELSE", "NULL"], self.case));
        found.extend(templates::own(own));
        found
    }
}

/// Steps that have an end, which nobody wants to write by hand.
const POSTGRES: &[(&str, &str)] = &[
    ("IF", "IF ${} THEN\n    ${}\nEND IF;"),
    ("ELSIF", "ELSIF ${} THEN\n    ${}"),
    ("CASE", "CASE ${}\n    WHEN ${} THEN ${}\nEND CASE;"),
    ("LOOP", "LOOP\n    ${}\nEND LOOP;"),
    ("WHILE", "WHILE ${} LOOP\n    ${}\nEND LOOP;"),
    ("FOR", "FOR ${row} IN ${} LOOP\n    ${}\nEND LOOP;"),
    ("FOREACH", "FOREACH ${item} IN ARRAY ${} LOOP\n    ${}\nEND LOOP;"),
    ("RAISE EXCEPTION", "RAISE EXCEPTION '${}';"),
    ("RAISE NOTICE", "RAISE NOTICE '${}';"),
    ("BEGIN", "BEGIN\n    ${}\nEND;"),
    ("EXCEPTION", "EXCEPTION\n    WHEN ${others} THEN\n        ${}"),
    ("GET DIAGNOSTICS", "GET DIAGNOSTICS ${} = ROW_COUNT;"),
];

const MYSQL: &[(&str, &str)] = &[
    ("IF", "IF ${} THEN\n    ${}\nEND IF;"),
    ("ELSEIF", "ELSEIF ${} THEN\n    ${}"),
    ("CASE", "CASE ${}\n    WHEN ${} THEN ${}\nEND CASE;"),
    ("LOOP", "${rows}: LOOP\n    ${}\nEND LOOP;"),
    ("WHILE", "WHILE ${} DO\n    ${}\nEND WHILE;"),
    ("REPEAT", "REPEAT\n    ${}\nUNTIL ${} END REPEAT;"),
    ("BEGIN", "BEGIN\n    ${}\nEND;"),
    ("DECLARE CURSOR", "DECLARE ${rows} CURSOR FOR ${};"),
    ("DECLARE HANDLER", "DECLARE ${CONTINUE} HANDLER FOR ${NOT FOUND} ${};"),
    ("SIGNAL", "SIGNAL SQLSTATE '45000' SET MESSAGE_TEXT = '${}';"),
];
