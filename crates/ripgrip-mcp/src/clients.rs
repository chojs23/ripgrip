//! Writes the way to the server into the settings of the AI tools on this computer.
//!
//! Each of them has a file with all of its MCP servers. Only the entry `ripgrip` is touched. If a file cannot be
//! read, it stays as it is.

use std::{
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use serde_json::{Map, Value as Json, json};
use toml_edit::{DocumentMut, InlineTable, Item, Table, value};

const NAME: &str = "ripgrip";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Client {
    ClaudeCode,
    Codex,
    Cursor,
    /// Also the one in VS Code, which has the same file.
    Copilot,
}

/// Where a client finds the server, and what lets it in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Way {
    pub address: String,
    pub key: String,
}

impl Client {
    pub const ALL: [Self; 4] = [Self::ClaudeCode, Self::Codex, Self::Cursor, Self::Copilot];

    pub fn label(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor",
            Self::Copilot => "GitHub Copilot",
        }
    }

    /// Whether somebody with this home folder uses it.
    pub fn is_installed(self, home: &Path) -> bool {
        self.file(home).exists() || home.join(self.folder()).is_dir()
    }

    fn folder(self) -> &'static str {
        match self {
            Self::ClaudeCode => ".claude",
            Self::Codex => ".codex",
            Self::Cursor => ".cursor",
            Self::Copilot => ".copilot",
        }
    }

    /// The settings that count for all projects of the user.
    pub fn file(self, home: &Path) -> PathBuf {
        match self {
            // Not in its folder.
            Self::ClaudeCode => home.join(".claude.json"),
            Self::Codex => home.join(".codex/config.toml"),
            Self::Cursor => home.join(".cursor/mcp.json"),
            Self::Copilot => home.join(".copilot/mcp-config.json"),
        }
    }

    /// The part of the file that leads to the server.
    pub fn config(self, way: &Way) -> String {
        match self {
            Self::Codex => {
                let mut document = DocumentMut::new();
                add_to_toml(&mut document, way).expect("it is empty");
                document.to_string()
            }
            _ => pretty(&json!({"mcpServers": {NAME: self.entry(way)}})),
        }
    }

    fn entry(self, way: &Way) -> Json {
        let headers = json!({"Authorization": bearer(way)});
        match self {
            // It knows the kind by the address.
            Self::Cursor => json!({"url": way.address, "headers": headers}),
            Self::Copilot => json!({"type": "http", "url": way.address, "headers": headers, "tools": ["*"]}),
            Self::ClaudeCode | Self::Codex => json!({"type": "http", "url": way.address, "headers": headers}),
        }
    }

    pub fn is_configured(self, home: &Path, way: &Way) -> bool {
        let Ok(text) = fs::read_to_string(self.file(home)) else { return false };
        let (address, key) = match self {
            Self::Codex => {
                let Ok(document) = text.parse::<DocumentMut>() else { return false };
                let entry = document.get("mcp_servers").and_then(|servers| servers.get(NAME));
                let get = |entry: &Item, name: &str| entry.get(name).and_then(Item::as_str).map(str::to_owned);
                let headers = entry.and_then(|entry| entry.get("http_headers"));
                (
                    entry.and_then(|entry| get(entry, "url")),
                    headers.and_then(|headers| headers.get("Authorization")?.as_str().map(str::to_owned)),
                )
            }
            _ => {
                let Ok(settings) = serde_json::from_str::<Json>(&text) else { return false };
                let entry = &settings["mcpServers"][NAME];
                let get = |value: &Json| value.as_str().map(str::to_owned);
                (get(&entry["url"]), get(&entry["headers"]["Authorization"]))
            }
        };
        address.as_deref() == Some(&way.address) && key == Some(bearer(way))
    }

    pub fn configure(self, home: &Path, way: &Way) -> io::Result<()> {
        let file = self.file(home);
        // The file can be a link into a folder where the user keeps all settings. The link has to stay.
        let file = fs::canonicalize(&file).unwrap_or(file);
        // The client may write its file at the same moment. Then this starts anew with what it has written.
        for _ in 0..5 {
            let before = match fs::read_to_string(&file) {
                Ok(text) => Some(text),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            };
            let after = self.with_entry(before.as_deref().unwrap_or_default(), way)?;
            if replace(&file, before.as_deref(), &after)? {
                return Ok(());
            }
        }
        Err(io::Error::other("another program keeps changing the file"))
    }

    fn with_entry(self, text: &str, way: &Way) -> io::Result<String> {
        if self == Self::Codex {
            let mut document: DocumentMut = text.parse().map_err(io::Error::other)?;
            add_to_toml(&mut document, way)?;
            return Ok(document.to_string());
        }
        let mut settings = match text.trim() {
            "" => Json::Object(Map::new()),
            text => serde_json::from_str(text)?,
        };
        let servers = settings.as_object_mut().map(|all| all.entry("mcpServers").or_insert_with(|| json!({})));
        let servers = servers.and_then(Json::as_object_mut).ok_or_else(|| unexpected("mcpServers"))?;
        servers.insert(NAME.into(), self.entry(way));
        Ok(pretty(&settings))
    }
}

fn add_to_toml(document: &mut DocumentMut, way: &Way) -> io::Result<()> {
    let servers = document.entry("mcp_servers").or_insert_with(|| {
        let mut servers = Table::new();
        // Without a line of its own, as it only has other tables in it.
        servers.set_implicit(true);
        Item::Table(servers)
    });
    let servers = servers.as_table_like_mut().ok_or_else(|| unexpected("mcp_servers"))?;
    let mut entry = Table::new();
    entry.insert("url", value(&way.address));
    entry.insert("http_headers", value(InlineTable::from_iter([("Authorization", bearer(way))])));
    servers.insert(NAME, Item::Table(entry));
    Ok(())
}

fn bearer(way: &Way) -> String {
    format!("Bearer {}", way.key)
}

fn pretty(settings: &Json) -> String {
    format!("{settings:#}\n")
}

fn unexpected(name: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("{name} is not a list of servers"))
}

/// Puts another text into a file, in one step. Returns false if the file is not as it was before.
fn replace(file: &Path, before: Option<&str>, after: &str) -> io::Result<bool> {
    let folder = file.parent().ok_or(io::ErrorKind::NotFound)?;
    fs::create_dir_all(folder)?;
    // Only the user can read a new one, which is right for a file with a key in it.
    let mut new = tempfile::NamedTempFile::new_in(folder)?;
    new.write_all(after.as_bytes())?;
    new.as_file().sync_all()?;
    if before.is_some() {
        fs::set_permissions(new.path(), fs::metadata(file)?.permissions())?;
    }
    if fs::read_to_string(file).ok().as_deref() != before {
        return Ok(false);
    }
    new.persist(file)?;
    Ok(true)
}
