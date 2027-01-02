//! Saves edited items: either all of them, or none.

use aws_sdk_dynamodb::{
    error::ProvideErrorMetadata as _,
    operation::execute_transaction::ExecuteTransactionError,
    types::{AttributeValue, ParameterizedStatement},
};
use ripgrip_sql::{Dialect, TokenKind, tokenize};

use super::{Connection, refused};
use crate::{DbError, Result, document::Node, session::maybe_saved};

/// More does not fit into a transaction.
const MAX_CHANGES: usize = 100;

impl Connection {
    /// Runs statements that [`crate::edit`] has written.
    pub async fn apply(&mut self, statements: &[String]) -> Result<()> {
        if self.read_only {
            return Err(DbError::query("Nothing was saved, as this data source is read-only"));
        }
        let changes = statements.iter().map(|sql| with_parameters(sql)).collect::<Result<Vec<_>>>()?;
        self.reader = None;
        self.has_written = true;
        match changes.as_slice() {
            // A transaction costs twice as much, and one change is never saved in part.
            [(sql, values)] => {
                let request = self.writer.execute_statement().statement(sql).set_parameters(values.clone());
                request.send().await.map_err(|error| {
                    let known = error.as_service_error().and_then(|e| Some(reason(e.code()?, e.message())));
                    known.map_or_else(|| maybe_saved(refused(error)), |reason| not_saved(&reason, &statements[0]))
                })?;
            }
            changes if changes.len() > MAX_CHANGES => {
                return Err(DbError::query(format!(
                    "Nothing was saved. DynamoDB saves up to {MAX_CHANGES} changes together, and these are {}",
                    changes.len()
                )));
            }
            changes => {
                let statement = |(sql, values): &(String, Option<Vec<AttributeValue>>)| {
                    ParameterizedStatement::builder().statement(sql).set_parameters(values.clone()).build()
                };
                let changes = changes.iter().map(statement).collect::<std::result::Result<Vec<_>, _>>();
                let changes = changes.map_err(|error| DbError::query(error.to_string()))?;
                // Each of these has a token, so DynamoDB knows one that it gets again.
                let request = self.client.execute_transaction().set_transact_statements(Some(changes));
                request.send().await.map_err(|error| {
                    let failed = error.as_service_error().and_then(|error| failed_change(error, statements));
                    failed.unwrap_or_else(|| maybe_saved(refused(error)))
                })?;
            }
        }
        Ok(())
    }
}

/// The change that made DynamoDB refuse all of them.
fn failed_change(error: &ExecuteTransactionError, statements: &[String]) -> Option<DbError> {
    let ExecuteTransactionError::TransactionCanceledException(cancelled) = error else { return None };
    // There is one for each change, also for those without a problem.
    let mut reasons = cancelled.cancellation_reasons().iter().zip(statements);
    reasons.find_map(|(found, sql)| {
        let code = found.code().filter(|code| *code != "None")?;
        Some(not_saved(&reason(code, found.message()), sql))
    })
}

fn not_saved(reason: &str, sql: &str) -> DbError {
    DbError::query(format!("Nothing was saved: {reason}\n{sql}"))
}

fn reason(code: &str, message: Option<&str>) -> String {
    // The only condition in these statements is the key.
    if code.starts_with("ConditionalCheckFailed") {
        return "this item does not exist any more".into();
    }
    message.unwrap_or(code).to_owned()
}

/// Takes the values out of a statement.
///
/// DynamoDB reads no more than 8 KB of a statement, but a value next to it can have any size
/// that an item can have. It also has no way to write bytes into a statement.
pub(super) fn with_parameters(sql: &str) -> Result<(String, Option<Vec<AttributeValue>>)> {
    let (mut out, mut values, mut end) = (String::new(), Vec::new(), 0);
    for token in tokenize(sql, Dialect::PartiQl) {
        // This is part of a value that is out already.
        if token.start < end {
            continue;
        }
        let text = &sql[token.range()];
        out.push_str(text);
        end = token.end;
        let is_insert = token.kind == TokenKind::Keyword && text == "VALUE";
        // Each sign is a token of its own. After two of the same, a set begins or ends.
        let is_comparison = matches!(text, "=" | "<" | ">") && !out.ends_with("<<") && !out.ends_with(">>");
        if !is_insert && !is_comparison {
            continue;
        }
        // This is the name of another attribute, and not a text.
        if sql[end..].trim_start().starts_with('"') {
            continue;
        }
        let Some((node, length)) = Node::parse_start(&sql[end..]) else { continue };
        end += length;
        out.push(' ');
        match node {
            // The item itself has to stay in the statement.
            Node::Map(attributes) if is_insert => {
                let names =
                    attributes.iter().map(|(name, _)| format!("{}: ?", Node::String(name.clone()).to_partiql()));
                out.push_str(&format!("{{{}}}", names.collect::<Vec<_>>().join(", ")));
                for (_, node) in attributes {
                    values.push(node.try_into()?);
                }
            }
            node => {
                out.push('?');
                values.push(node.try_into()?);
            }
        }
    }
    // DynamoDB does not take a list without any.
    Ok((out, Some(values).filter(|values| !values.is_empty())))
}
