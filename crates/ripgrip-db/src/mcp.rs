//! What the user lets AI tools read. The crate `ripgrip-mcp` has the server that they ask.

use std::{collections::BTreeSet, fs};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Result, Store};

/// Nothing at first: what a tool reads goes to the AI service behind it, so only the user can decide about that.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpAccess {
    pub is_on: bool,
    /// Where the tools look for the app. `None` until it is on for the first time.
    pub port: Option<u16>,
    /// The ids of the data sources that they may read.
    pub sources: BTreeSet<Uuid>,
    /// Those of them where they may also change something, after the user has seen the statement.
    pub writes: BTreeSet<Uuid>,
}

impl Store {
    /// The key that lets an AI tool in. It has a file of its own, as settings can be exported.
    pub fn mcp_key(&self) -> Result<String> {
        let key = fs::read_to_string(self.private_file("mcp-key")?)?;
        if key.is_empty() { self.renew_mcp_key() } else { Ok(key) }
    }

    /// Those who have the old key do not get in any more.
    pub fn renew_mcp_key(&self) -> Result<String> {
        let key = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        fs::write(self.private_file("mcp-key")?, &key)?;
        Ok(key)
    }
}
