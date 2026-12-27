//! A statement of somebody else, such as an AI tool, that the user has allowed.

use std::time::Duration;

use ripgrip_sql::split;

use super::{Finish, Session, reader::within};
use crate::{DbError, Engine, Result, ResultSet, Window, undo::Keeper};

/// Takes the one statement out of a text.
pub fn one_statement(text: &str, engine: Engine) -> Result<&str> {
    match &split(text, engine.dialect())[..] {
        [statement] => Ok(&text[statement.range.clone()]),
        _ => Err(DbError::query("Only one statement at a time runs here")),
    }
}

impl Session {
    /// Runs one statement, and then ends the session, so nothing that it sets or starts is there for the next one.
    /// It is stopped after this time, and when nobody waits for it any more.
    pub async fn run_once(
        mut self,
        asker: &str,
        sql: &str,
        limit: usize,
        keeper: Option<&Keeper>,
        time: Duration,
    ) -> Result<(Vec<ResultSet>, Finish)> {
        if let Some(log) = self.log_mut() {
            log.asker = Some(asker.into());
        }
        let (canceller, window) = (self.canceller(), Window::first(limit));
        let work = async {
            match keeper {
                Some(keeper) => self.query_keeping(sql, window, keeper).await.map(|(done, _)| done),
                None => self.query(sql, window).await,
            }
        };
        let done = within(canceller, time, work).await?;
        match self.in_transaction() {
            true => Err(DbError::query("Transactions do not work here, as each statement has a session of its own")),
            false => Ok(done),
        }
    }
}
