//! Saves what somebody has edited in a table: either all of it, or nothing.

use bson::doc;

use super::{Connection, commands::after};
use crate::{
    DbError, Result,
    session::maybe_saved,
    shell::{self, Statement},
};

impl Connection {
    /// Runs statements that [`crate::edit`] has written. Each of them is for one document.
    pub async fn apply(&mut self, statements: &[String]) -> Result<()> {
        // A single change is never saved in part, and this may be a server without transactions.
        if self.stream.is_none() {
            self.stream = Some(self.server.connect().await?);
        }
        let has_transactions = self.stream.as_ref().is_some_and(|stream| stream.has_transactions);
        if statements.len() < 2 || !has_transactions {
            for (index, statement) in statements.iter().enumerate() {
                self.apply_one(statement).await.map_err(|error| after(index, maybe_saved(error)))?;
            }
            return Ok(());
        }
        self.transactions += 1;
        let number = doc! { "txnNumber": self.transactions, "autocommit": false };
        self.transaction = number.clone();
        self.transaction.insert("startTransaction", true);
        let mut saved = Ok(());
        for statement in statements {
            saved = self.apply_one(statement).await;
            if saved.is_err() {
                break;
            }
        }
        self.transaction = number;
        let end = if saved.is_ok() { "commitTransaction" } else { "abortTransaction" };
        let ended = self.command("admin", doc! { end: 1 }).await;
        self.transaction.clear();
        // The first error explains the problem. After it the server ends the transaction by itself.
        saved.map_err(|error| DbError { message: format!("Nothing was saved: {}", error.message), ..error })?;
        ended.map(|_| ()).map_err(maybe_saved)
    }

    async fn apply_one(&mut self, statement: &str) -> Result<()> {
        let Statement::Chain(chain) = shell::statement(statement)? else {
            return Err(DbError::query("This does not write to a collection"));
        };
        let count = self.write_one(chain).await.map_err(|error| DbError {
            message: format!("{}\n{statement}", error.message),
            position: None,
            ..error
        })?;
        match count {
            1 => Ok(()),
            _ => Err(DbError::query(format!("This document does not exist any more\n{statement}"))),
        }
    }
}
