//! The folders of the user that are always in view.

use std::path::PathBuf;

use crate::{
    Result, Store,
    store::{read_optional, write_atomic},
};

impl Store {
    /// They can be attached again within seconds, so a broken file counts as none.
    pub fn load_folders(&self) -> Vec<PathBuf> {
        let text = read_optional(&self.root.join("folders.json")).ok().flatten();
        text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn save_folders(&self, folders: &[PathBuf]) -> Result<()> {
        write_atomic(&self.root.join("folders.json"), &serde_json::to_string_pretty(folders)?)
    }
}
