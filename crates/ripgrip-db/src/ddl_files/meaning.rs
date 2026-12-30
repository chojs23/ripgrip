//! Whether two pieces of SQL mean the same.
//!
//! A server does not keep an expression as somebody has written it. PostgreSQL turns `status IN ('new', 'paid')` into
//! `status::text = ANY (ARRAY['new'::text, 'paid'::text])`, for example. This undoes the usual changes. If in
//! doubt, two texts differ: then the user sees a change that is none, and not the other way around.

use ripgrip_sql::{Dialect, Token, TokenKind, tokenize};

use crate::{Engine, copy::string_value};

/// How tight the operators bind, from `OR` to those that hold the tightest.
fn strength(word: &str) -> Option<u8> {
    Some(match word {
        "or" | "||or" => 1,
        "and" => 2,
        "not" => 3,
        "is" | "isnull" | "notnull" => 4,
        "=" | "<" | ">" | "<=" | ">=" | "<>" => 5,
        "between" | "in" | "like" | "ilike" | "similar" | "~~" | "~~*" | "!~~" | "!~~*" | "rlike" | "regexp" => 6,
        "+" | "-" => 8,
        "*" | "/" | "%" => 9,
        "^" => 10,
        "::" => 12,
        word if word.chars().all(|c| "<>=!~|&#@?:".contains(c)) && !word.is_empty() => 7,
        _ => return None,
    })
}

/// The words of an expression or a query in the form that all ways to write it share.
pub(super) fn meaning(engine: Engine, sql: &str) -> Vec<String> {
    let mut words = words(engine, sql);
    if engine.is_postgres_like() {
        words = without_casts(words);
        words = as_lists(words);
    }
    if engine == Engine::SqlServer {
        words = without_lists(words);
    }
    without_parentheses(as_comparisons(words))
}

pub(super) fn same(engine: Engine, a: &str, b: &str) -> bool {
    a == b || meaning(engine, a) == meaning(engine, b)
}

/// The same for a query. A server writes the source in front of each column, which nobody else has to.
pub(super) fn same_query(engine: Engine, a: &str, b: &str) -> bool {
    let read = |sql: &str| {
        let mut words = meaning(engine, sql);
        // `o.id AS id`
        words.dedup_by(|word, before| word == before && word.starts_with(|c: char| c.is_alphabetic() || c == '_'));
        words
    };
    let (a, b) = (read(a), read(b));
    let (mut left, mut right) = (0, 0);
    // The name and the dot, if they only stand on this side.
    let is_extra = |words: &[String], at: usize| words.get(at + 1).is_some_and(|word| word == ".");
    while left < a.len() || right < b.len() {
        match (a.get(left), b.get(right)) {
            (Some(one), Some(other)) if one == other && is_extra(&a, left) == is_extra(&b, right) => {
                left += 1;
                right += 1;
            }
            _ if is_extra(&a, left) && !is_extra(&b, right) => left += 2,
            _ if is_extra(&b, right) && !is_extra(&a, left) => right += 2,
            _ => return false,
        }
    }
    true
}

fn words(engine: Engine, sql: &str) -> Vec<String> {
    let dialect = engine.dialect();
    let tokens: Vec<Token> = tokenize(sql, dialect).into_iter().filter(|token| !token.is_trivia()).collect();
    let mut words: Vec<String> = Vec::with_capacity(tokens.len());
    let mut end = 0;
    let mut was_operator = false;
    for token in &tokens {
        let text = &sql[token.range()];
        let is_operator = token.kind == TokenKind::Operator && !matches!(text, "[" | "]");
        match token.kind {
            // `>=` comes in two tokens.
            TokenKind::Operator if is_operator && was_operator && token.start == end && text != "-" => {
                words.last_mut().expect("there was one before").push_str(text);
            }
            TokenKind::String => {
                // MySQL writes the character set in front, as in `_utf8mb4'new'`.
                if dialect == Dialect::Mysql && words.last().is_some_and(|word| word.starts_with("_utf8")) {
                    words.pop();
                }
                words.push(format!("'{}", string_value(engine, text).unwrap_or_else(|| text.to_owned())));
            }
            TokenKind::QuotedIdent => words.push(match dialect.is_postgres_like() {
                true => ripgrip_sql::unquote(text),
                false => ripgrip_sql::unquote(text).to_lowercase(),
            }),
            TokenKind::Punct if text == ";" => {}
            _ => words.push(text.to_lowercase()),
        }
        (end, was_operator) = (token.end, is_operator);
    }
    let mut plain: Vec<String> = Vec::with_capacity(words.len());
    for word in words {
        let last = plain.last().map(String::as_str);
        match (last, word.as_str()) {
            // `a AS b` and `a b`, `LEFT OUTER JOIN` and `LEFT JOIN`, `ORDER BY a ASC` and `ORDER BY a`
            (_, "as" | "outer" | "asc") => {}
            (Some("inner"), "join") => *plain.last_mut().expect("it is there") = word,
            (_, "!=") => plain.push("<>".into()),
            (Some("not"), "like") if dialect.is_postgres_like() => {
                *plain.last_mut().expect("it is there") = "!~~".into()
            }
            (Some("not"), "ilike") if dialect.is_postgres_like() => {
                *plain.last_mut().expect("it is there") = "!~~*".into();
            }
            (_, "like") if dialect.is_postgres_like() => plain.push("~~".into()),
            (_, "ilike") if dialect.is_postgres_like() => plain.push("~~*".into()),
            (_, "now") if dialect == Dialect::Mysql => plain.push("current_timestamp".into()),
            _ => plain.push(word),
        }
    }
    if dialect == Dialect::Mysql {
        // `now()`, `current_timestamp()` and `CURRENT_TIMESTAMP`
        let is_empty_call = |at: usize| {
            plain[at] == "current_timestamp" && plain.get(at + 1..at + 3) == Some(&["(".into(), ")".into()])
        };
        let calls: Vec<usize> = (0..plain.len()).filter(|at| is_empty_call(*at)).collect();
        calls.into_iter().rev().for_each(|at| _ = plain.drain(at + 1..at + 3));
        without_widths(&mut plain);
    }
    plain
}

/// MariaDB still writes how many digits of a number to show, as in `int(11)`. Both count rows with `count(0)`.
fn without_widths(words: &mut Vec<String>) {
    const NUMBERS: [&str; 5] = ["tinyint", "smallint", "mediumint", "int", "bigint"];
    for word in words.iter_mut().filter(|word| *word == "integer") {
        *word = "int".into();
    }
    for at in (1..words.len().saturating_sub(2)).rev() {
        if words[at] != "(" || words[at + 2] != ")" {
            continue;
        }
        if words[at - 1] == "count" && words[at + 1] == "*" {
            words[at + 1] = "0".into();
        }
        let is_flag = (&*words[at - 1], &*words[at + 1]) == ("tinyint", "1");
        if NUMBERS.contains(&&*words[at - 1]) && is_value(&words[at + 1]) && !is_flag {
            words.drain(at..at + 3);
        }
    }
}

/// The place behind the parenthesis that closes the one at `open`.
fn closed(words: &[String], open: usize) -> usize {
    let mut depth = 0_usize;
    for (at, word) in words.iter().enumerate().skip(open) {
        match word.as_str() {
            "(" | "[" => depth += 1,
            ")" | "]" => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0 {
            return at + 1;
        }
    }
    words.len()
}

fn is_value(word: &str) -> bool {
    word.starts_with(|c: char| c == '\'' || c.is_ascii_digit())
}

/// Takes away the types that PostgreSQL writes behind each value, and `text` behind a column.
fn without_casts(words: Vec<String>) -> Vec<String> {
    let mut plain: Vec<String> = Vec::with_capacity(words.len());
    let mut at = 0;
    while at < words.len() {
        if words[at] != "::" && words[at] != ":::" {
            plain.push(words[at].clone());
            at += 1;
            // `(2)::numeric`
            if let [.., open, value, close] = &plain[..]
                && (&**open, &**close) == ("(", ")")
                && is_value(value)
                && words.get(at).is_some_and(|word| word == "::")
            {
                let value = value.clone();
                plain.truncate(plain.len() - 3);
                plain.push(value);
            }
            continue;
        }
        let start = at + 1;
        let mut end = start + 1;
        while words.get(end).is_some_and(|word| word == ".") {
            end += 2;
        }
        while words
            .get(end)
            .is_some_and(|word| matches!(word.as_str(), "varying" | "precision" | "with" | "without" | "time" | "zone"))
        {
            end += 1;
        }
        if words.get(end).is_some_and(|word| word == "(") {
            end = closed(&words, end);
        }
        while words.get(end).is_some_and(|word| word == "[") {
            end = closed(&words, end);
        }
        let end = end.min(words.len());
        let is_text = matches!(words[start..end].first().map(String::as_str), Some("text" | "regclass" | "string"));
        // CockroachDB only tells the type with three colons, and changes nothing.
        let is_free = words[at] == ":::" || is_text || plain.last().is_some_and(|word| is_value(word));
        if !is_free {
            plain.extend(words[at..end].iter().cloned());
        }
        at = end;
    }
    plain
}

/// `= ANY (ARRAY[…])` is `IN (…)`, and `<> ALL (ARRAY[…])` is `NOT IN (…)`.
fn as_lists(words: Vec<String>) -> Vec<String> {
    let mut plain: Vec<String> = Vec::with_capacity(words.len());
    let mut at = 0;
    while at < words.len() {
        let how = match (words[at].as_str(), words.get(at + 1).map(String::as_str)) {
            ("=", Some("any")) => &["in"][..],
            ("<>", Some("all")) => &["not", "in"][..],
            _ => &[][..],
        };
        let mut open = at + 2;
        while words.get(open).is_some_and(|word| word == "(") {
            open += 1;
        }
        let is_array = !how.is_empty() && open > at + 2 && words.get(open).is_some_and(|word| word == "array");
        if !is_array || words.get(open + 1).is_none_or(|word| word != "[") {
            plain.push(words[at].clone());
            at += 1;
            continue;
        }
        let end = closed(&words, open + 1);
        plain.extend(how.iter().map(|word| (*word).to_owned()));
        plain.push("(".into());
        plain.extend(words[open + 2..end - 1].iter().cloned());
        plain.push(")".into());
        at = (end + open - at - 2).min(words.len());
    }
    plain
}

/// `a IN (1, 2)` is `(a = 2 OR a = 1)`, in this order.
fn without_lists(words: Vec<String>) -> Vec<String> {
    let is_list = |at: usize| {
        let end = closed(&words, at + 1);
        words[at] == "in"
            && words.get(at + 1).is_some_and(|word| word == "(")
            && words[at + 2..end - 1]
                .iter()
                .enumerate()
                .all(|(n, word)| if n % 2 == 0 { is_value(word) } else { word == "," })
    };
    let Some(at) = (1..words.len()).find(|at| is_list(*at)) else { return words };
    let end = closed(&words, at + 1);
    let is_not = words[at - 1] == "not";
    let last = at - usize::from(is_not);
    let start = if last >= 3 && words[last - 2] == "." { last - 3 } else { last.saturating_sub(1) };
    let mut new = words[..start].to_vec();
    new.extend(is_not.then(|| "not".to_owned()));
    new.push("(".into());
    for value in words[at + 2..end - 1].iter().step_by(2).rev() {
        if new.last().is_some_and(|word| word != "(") {
            new.push("or".into());
        }
        new.extend(words[start..last].iter().cloned());
        new.extend(["=".into(), value.clone()]);
    }
    new.push(")".into());
    new.extend(words[end..].iter().cloned());
    without_lists(new)
}

/// `a BETWEEN 1 AND 5` is `a >= 1 AND a <= 5`.
fn as_comparisons(words: Vec<String>) -> Vec<String> {
    let Some(at) = words.iter().position(|word| word == "between") else { return words };
    let is_name = |word: &String| word.chars().all(|c| c.is_alphanumeric() || c == '_');
    let start = if at >= 3 && words[at - 2] == "." { at - 3 } else { at.saturating_sub(1) };
    let and = words.iter().skip(at).position(|word| word == "and").map(|and| and + at);
    let is_plain = at > 0 && is_name(&words[at - 1]) && words[at - 1] != "not";
    let (Some(and), true) = (and, is_plain) else { return words };
    let operand = &words[start..at];
    let new = [&words[..at], &[">=".into()], &words[at + 1..=and], operand, &["<=".into()], &words[and + 1..]].concat();
    as_comparisons(new)
}

/// Without those that change nothing. A pair stays if what is inside does not bind tighter than what stands next to it.
fn without_parentheses(mut words: Vec<String>) -> Vec<String> {
    let mut at = 0;
    while at < words.len() {
        if words[at] != "(" {
            at += 1;
            continue;
        }
        let end = closed(&words, at);
        let before = at.checked_sub(1).map(|before| words[before].as_str());
        if is_needless(before, &words[at + 1..end.saturating_sub(1).max(at + 1)], words.get(end).map(String::as_str)) {
            words.remove(end - 1);
            words.remove(at);
            // What is now here can start with one too.
            continue;
        }
        at += 1;
    }
    words
}

fn is_needless(before: Option<&str>, inside: &[String], after: Option<&str>) -> bool {
    const STARTS: [&str; 19] = [
        "(", ",", "[", "from", "where", "on", "when", "then", "else", "case", "select", "having", "return", "check",
        "default", "distinct", "by", "limit", "union",
    ];
    // Behind a name, they hold the arguments of a function or a list of columns.
    let left = match before {
        None => 0,
        Some(word) if STARTS.contains(&word) => 0,
        Some("in" | "any" | "all" | "exists" | "values") => return false,
        Some(word) => match strength(word) {
            Some(strength) => strength,
            None => return false,
        },
    };
    let right = after.and_then(strength).unwrap_or(0);
    let (mut depth, mut weakest) = (0_usize, u8::MAX);
    for (index, word) in inside.iter().enumerate() {
        match word.as_str() {
            "(" | "[" => depth += 1,
            ")" | "]" => depth = depth.saturating_sub(1),
            "," | "select" | "with" | "values" if depth == 0 => return false,
            _ if depth > 0 => {}
            word => {
                let is_sign =
                    matches!(word, "-" | "+") && index.checked_sub(1).is_none_or(|i| strength(&inside[i]).is_some());
                if let Some(strength) = strength(word) {
                    weakest = weakest.min(if is_sign { 11 } else { strength });
                }
            }
        }
    }
    !inside.is_empty() && weakest > left && weakest >= right
}
