//! Columns and views that only the user knows. The database does not have them, so no other SQL can use them.

use ripgrip_sql::{Token, TokenKind, name_of, tokenize};
use serde::{Deserialize, Serialize};

use crate::{Engine, TableNote, TableNotes, edit::quote};

/// A value for each row of a table, worked out from its columns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualColumn {
    pub name: String,
    /// SQL without an [`expression_problem`](ripgrip_sql::expression_problem).
    pub expression: String,
}

impl TableNote for Vec<VirtualColumn> {
    const FOLDER: &'static str = "virtual_columns";
}

/// The statement behind a virtual view.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualView(pub String);

impl TableNote for VirtualView {
    const FOLDER: &'static str = "virtual_views";
}

/// By the schema and the name.
pub type VirtualViews = TableNotes<VirtualView>;

impl VirtualColumn {
    /// In parentheses, so that it stays one value next to an operator.
    fn value(&self) -> String {
        format!("({})", self.expression)
    }

    /// What stands behind `SELECT *`.
    pub(crate) fn item(&self, engine: Engine) -> String {
        format!(", {} AS {}", self.value(), quote(engine, &self.name))
    }

    /// The same condition for a `WHERE`, where no database knows the names that `SELECT` gives.
    pub fn expand(columns: &[Self], engine: Engine, condition: &str) -> String {
        let is_named = |token: &Token, column: &&Self| {
            let word = &condition[token.range()];
            match token.kind {
                TokenKind::Ident => word.eq_ignore_ascii_case(&column.name),
                TokenKind::QuotedIdent => name_of(word, engine.dialect()) == column.name,
                _ => false,
            }
        };
        let mut expanded = String::with_capacity(condition.len());
        // A name behind a dot is that of a real column.
        let mut is_after_dot = false;
        for token in tokenize(condition, engine.dialect()) {
            // `year` can be such a column, and `year(…)` still the function.
            let is_other = is_after_dot || condition[token.end..].starts_with('(');
            match columns.iter().find(|column| !is_other && is_named(&token, column)) {
                Some(column) => expanded.push_str(&column.value()),
                None => expanded.push_str(&condition[token.range()]),
            }
            if !token.is_trivia() {
                is_after_dot = &condition[token.range()] == ".";
            }
        }
        expanded
    }
}
