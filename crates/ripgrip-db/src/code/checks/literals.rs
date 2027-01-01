//! Texts that stand for something that they cannot be.

use jiff::civil::Date;
use ripgrip_sql::{TokenKind, outline::ClauseKind};

use super::{Check, Checker};
use crate::{
    ColumnInfo, Engine,
    code::names::Found,
    copy::{Family, string_value},
};

/// Words that PostgreSQL reads as a time.
const TIMES: &[&str] =
    &["now", "today", "tomorrow", "yesterday", "epoch", "infinity", "+infinity", "-infinity", "allballs"];

impl Checker<'_, '_> {
    /// Texts that a condition compares with a column, or that are marked as a time.
    pub(super) fn compared_texts(&mut self, index: usize) {
        let outline = self.outline;
        let is_text = |index: usize| outline.tokens.get(index).is_some_and(|token| token.kind == TokenKind::String);
        if index == 0 {
            return;
        }
        if is_text(index) && outline.is_any(index - 1, &["DATE", "TIMESTAMP"]) {
            let text = string_value(self.engine, outline.str(index));
            if text.is_some_and(|text| self.is_no_time(&text)) {
                self.add(Check::WrongValue, &(index..index + 1), "There is no such date or time.", Vec::new());
            }
            return;
        }
        let is_sign = |index: &usize| outline.is_any(*index, &["=", "<", ">", "!", "<=", ">=", "<>", "!="]);
        // The text can also be only a part of the value.
        let ends = [
            "", ")", ",", ";", "AND", "OR", "GROUP", "ORDER", "LIMIT", "HAVING", "UNION", "THEN", "JOIN", "LEFT",
            "INNER",
        ];
        let is_whole = |index: usize| outline.is_any(index + 1, &ends);
        let (before, texts) = if outline.is(index, "IN") && outline.is(index + 1, "(") {
            let values = outline.list(index + 2..outline.close(index + 1)).into_iter();
            let texts = values.filter(|value| value.len() == 1).map(|value| value.start).filter(|i| is_text(*i));
            (index, texts.collect())
        } else if is_text(index) && is_whole(index) && outline.is(index - 1, "BETWEEN") {
            (index - 1, vec![index])
        } else if is_text(index) && is_whole(index) && is_sign(&(index - 1)) {
            let Some(column) = (0..index).rev().find(|index| !is_sign(index)) else { return };
            (column + 1, vec![index])
        } else {
            return;
        };
        let clause = outline.query_at(index).and_then(|query| outline.clause_at(query, index));
        let in_condition = clause
            .is_some_and(|clause| matches!(clause.kind, ClauseKind::Where | ClauseKind::Having | ClauseKind::From));
        let column = before.checked_sub(if outline.is(before.wrapping_sub(1), "NOT") { 2 } else { 1 });
        if let Some(column) = column.filter(|_| in_condition && !texts.is_empty())
            && outline.is_name(column)
            && self.is_column(column)
            && let Found::Field(field) = self.names.column(column)
            && let Some(info) = field.info
        {
            for text in texts {
                self.text(text, info, false);
            }
        }
    }

    /// Checks a text that goes into a column or is compared with it.
    pub(super) fn text(&mut self, index: usize, info: &ColumnInfo, is_written: bool) {
        let Some(text) = string_value(self.engine, self.outline.str(index)) else { return };
        let name = &info.name;
        // SQLite puts any value into any column.
        let is_strict = self.engine != Engine::Sqlite;
        let (check, message) = match Family::of(self.engine, &info.type_name) {
            Family::Char(limit) | Family::Varchar(limit) if is_strict && is_written => {
                // Spaces at the end are cut off without an error.
                let length = text.trim_end_matches(' ').chars().count();
                if length <= limit as usize {
                    return;
                }
                (Check::LongText, format!("{name} holds at most {limit} characters, and this has {length}."))
            }
            // It is the same as `NULL`.
            _ if self.engine == Engine::Oracle && text.is_empty() => return,
            // SQL Server takes an empty text for a zero, and money can have its sign.
            _ if self.engine == Engine::SqlServer && (text.trim().is_empty() || text.contains('$')) => return,
            family if family.is_number() && is_strict && !is_number(&text) => {
                (Check::WrongValue, format!("{name} holds numbers, and this is none."))
            }
            Family::Date | Family::Timestamp | Family::Moment if self.is_no_time(&text) => {
                (Check::WrongValue, "There is no such date or time.".to_owned())
            }
            _ => return,
        };
        self.add(check, &(index..index + 1), message, Vec::new());
    }

    /// Only for what is surely wrong. PostgreSQL reads times in many ways, such as `Jan 5 2024`.
    fn is_no_time(&self, text: &str) -> bool {
        let text = text.trim();
        // There it stands for the first day of 1900.
        if self.engine == Engine::SqlServer && text.is_empty() {
            return false;
        }
        if !text.contains(|c: char| c.is_ascii_digit()) {
            let is_known = TIMES.iter().any(|word| text.eq_ignore_ascii_case(word));
            return self.engine != Engine::Sqlite && !is_known;
        }
        let end = text.find(['T', 't', ' ']).unwrap_or(text.len());
        let (day, time) = text.split_at(end);
        let parts: Vec<Option<i16>> = day.split('-').map(|part| part.parse().ok()).collect();
        let [Some(year @ 1..=9999), Some(month), Some(day)] = parts[..] else { return false };
        // MySQL can store a date without its day.
        if self.engine == Engine::Mysql && (month == 0 || day == 0) {
            return false;
        }
        let (month, day) = (i8::try_from(month).unwrap_or(i8::MAX), i8::try_from(day).unwrap_or(i8::MAX));
        let digits = |part: &str| part.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u8>().ok();
        let limits = [24, 59, 60];
        let mut parts = time.get(1..).unwrap_or_default().trim_start().split(':').map(digits).zip(limits);
        Date::new(year, month, day).is_err() || parts.any(|(part, limit)| part.is_some_and(|part| part > limit))
    }
}

/// Also for what is almost one, such as `1_000`, which not every server reads.
fn is_number(text: &str) -> bool {
    let text = text.trim().trim_start_matches(['+', '-', '.']);
    let words = ["nan", "inf", "infinity"];
    text.starts_with(|c: char| c.is_ascii_digit()) || words.iter().any(|word| text.eq_ignore_ascii_case(word))
}
