//! Sends many new rows at once.
//!
//! Every other text of a statement is a new statement for the server, and it takes much longer to read one than to add
//! a row. So the values of all rows go along with a single statement.

use oracledb::ToDbValue;
use ripgrip_sql::{Dialect, Token, TokenKind, tokenize};

use super::{Connection, Worker, problem};
use crate::{ErrorKind, Result};

/// One value of a row, as far as it can be sent apart from the statement.
#[derive(Debug, PartialEq, Eq)]
enum Cell {
    Null,
    /// What stands before and behind the value, and the value.
    Bound([String; 2], String),
}

/// The statement for all rows, and the values of each one.
#[derive(Debug, PartialEq, Eq)]
struct Rows {
    sql: String,
    values: Vec<Vec<Option<String>>>,
}

impl Rows {
    /// `None` if the rows have something that differs in more than its value.
    fn read(head: &str, rows: &[String]) -> Option<Self> {
        let mut forms: Vec<Option<[String; 2]>> = Vec::new();
        let mut values = Vec::with_capacity(rows.len());
        for row in rows {
            let cells = cells(row)?;
            forms.resize(cells.len().max(forms.len()), None);
            if cells.len() != forms.len() {
                return None;
            }
            let mut row = Vec::with_capacity(cells.len());
            for (cell, known) in cells.into_iter().zip(&mut forms) {
                row.push(match cell {
                    Cell::Null => None,
                    Cell::Bound(form, _) if known.as_ref().is_some_and(|known| *known != form) => return None,
                    Cell::Bound(form, value) => {
                        *known = Some(form);
                        Some(value)
                    }
                });
            }
            values.push(row);
        }
        let names = forms.iter().enumerate().map(|(index, form)| {
            let [before, behind] = form.as_ref().map_or(["", ""], |[before, behind]| [before, behind]);
            format!("{before}:{}{behind}", index + 1)
        });
        Some(Self { sql: format!("{head}({})", names.collect::<Vec<_>>().join(", ")), values })
    }
}

/// The values of a row such as `(1, 'a', TO_DATE('2024-02-03', 'YYYY-MM-DD'), NULL)`.
fn cells(row: &str) -> Option<Vec<Cell>> {
    let tokens: Vec<Token> = tokenize(row, Dialect::Oracle).into_iter().filter(|token| !token.is_trivia()).collect();
    let word = |token: &Token| &row[token.range()];
    let [open, inside @ .., close] = &tokens[..] else { return None };
    if (word(open), word(close)) != ("(", ")") {
        return None;
    }
    let (mut cells, mut depth, mut start) = (Vec::new(), 0, 0);
    for (index, token) in inside.iter().enumerate() {
        match word(token) {
            "(" => depth += 1,
            ")" => depth -= 1,
            "," if depth == 0 => {
                cells.push(cell(row, &inside[start..index])?);
                start = index + 1;
            }
            _ => {}
        }
    }
    cells.push(cell(row, &inside[start..])?);
    Some(cells)
}

fn cell(row: &str, tokens: &[Token]) -> Option<Cell> {
    let word = |token: &Token| &row[token.range()];
    let text = |token: &Token| {
        let text = word(token).strip_prefix('\'')?.strip_suffix('\'')?;
        (token.kind == TokenKind::String).then(|| text.replace("''", "'"))
    };
    let bound = |before: &str, value: String, behind: &str| Some(Cell::Bound([before.into(), behind.into()], value));
    match tokens {
        [null] if word(null).eq_ignore_ascii_case("NULL") => Some(Cell::Null),
        [token] if token.kind == TokenKind::String => bound("", text(token)?, ""),
        [number] | [_, number] if number.kind == TokenKind::Number => {
            let sign = tokens.first().filter(|_| tokens.len() == 2).map_or("", word);
            let digits = word(number);
            let is_plain = digits.bytes().all(|letter| letter.is_ascii_digit() || letter == b'.');
            (is_plain && matches!(sign, "" | "-")).then(|| bound("TO_NUMBER(", format!("{sign}{digits}"), ")"))?
        }
        [name, open, value, close] if (word(name), word(open), word(close)) == ("HEXTORAW", "(", ")") => {
            bound("HEXTORAW(", text(value)?, ")")
        }
        [name, open, value, comma, format, close]
            if (word(name), word(open), word(comma), word(close)) == ("TO_DATE", "(", ",", ")") =>
        {
            bound("TO_DATE(", text(value)?, &format!(", {})", word(format)))
        }
        _ => None,
    }
}

impl Connection {
    /// Adds the rows, or says that it has not done so, as they have to go one by one. `head` is the `INSERT` up to the
    /// first row.
    pub async fn add_rows(&mut self, head: &str, rows: &[String]) -> Result<bool> {
        let Some(rows) = Rows::read(head, rows) else { return Ok(false) };
        let commits = !self.in_transaction;
        let added = self.on_thread(move |worker| worker.call(|worker| worker.add_rows(&rows, commits))).await?;
        added.map_err(|error| match error.kind {
            ErrorKind::Connection => self.calls.relay.problem().unwrap_or(error),
            _ => error,
        })
    }
}

impl Worker {
    fn add_rows(&mut self, rows: &Rows, commits: bool) -> Result<bool> {
        const SAVE: &str = "SAVEPOINT ripgrip_rows";
        const UNDO: &str = "ROLLBACK TO SAVEPOINT ripgrip_rows";
        let values: Vec<Vec<&dyn ToDbValue>> =
            rows.values.iter().map(|row| row.iter().map(|value| value as &dyn ToDbValue).collect()).collect();
        let values: Vec<&[&dyn ToDbValue]> = values.iter().map(Vec::as_slice).collect();
        self.conn.execute(SAVE, &[]).map_err(problem)?;
        match self.conn.execute_batch(&rows.sql, &values[..]).map_err(problem) {
            Ok(_) => {
                if commits {
                    self.end(true)?;
                }
                Ok(true)
            }
            // The rows before the one with the error are in. What is wrong comes out when they go the other way.
            Err(error) if error.kind == ErrorKind::Query => {
                self.conn.execute(UNDO, &[]).map_err(problem)?;
                log::debug!("rows at once: {}", error.message);
                Ok(false)
            }
            Err(error) => {
                if commits {
                    let _ = self.end(false);
                }
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sends_the_values_of_all_rows_with_one_statement() {
        let rows = ["(1, 'it''s', NULL, HEXTORAW('00ff'))", "(-2.5, NULL, TO_DATE('2024-02-03', 'YYYY-MM-DD'), NULL)"];
        let read = Rows::read("INSERT INTO t VALUES ", &rows.map(String::from)).unwrap();
        assert_eq!(read.sql, "INSERT INTO t VALUES (TO_NUMBER(:1), :2, TO_DATE(:3, 'YYYY-MM-DD'), HEXTORAW(:4))");
        let text = |text: &str| Some(text.to_owned());
        assert_eq!(
            read.values,
            [[text("1"), text("it's"), None, text("00ff")], [text("-2.5"), None, text("2024-02-03"), None]]
        );
    }
}
