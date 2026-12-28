//! Asks Redis how it is doing.

use std::collections::HashMap;

use super::{
    Connection,
    protocol::Reply,
    rows::{self, column},
};
use crate::{
    Result, ResultSet, Value, ValueKind,
    status::{Measure, ServerStatus, StatusList, Stop, fact, share},
};

/// How many slow commands to show. A server keeps 128, if nobody has changed that.
const MAX_COMMANDS: &str = "128";

impl Connection {
    pub async fn version(&mut self) -> Result<String> {
        let report = self.call(&["INFO", "server"]).await?.into_text();
        let version = report.lines().find_map(|line| line.strip_prefix("redis_version:"));
        Ok(version.unwrap_or_default().trim_end().to_owned())
    }

    pub async fn status(&mut self) -> Result<ServerStatus> {
        let report = self.call(&["INFO"]).await?.into_text();
        let info: HashMap<&str, &str> = report.lines().filter_map(|line| line.trim_end().split_once(':')).collect();
        let text = |name: &str| info.get(name).copied().unwrap_or_default();
        let number = |name: &str| text(name).parse::<u64>().unwrap_or_default();
        // One line for each database, such as `db0:keys=4,expires=0`.
        let databases = info.iter().filter(|(name, _)| {
            name.strip_prefix("db").is_some_and(|number| number.bytes().all(|byte| byte.is_ascii_digit()))
        });
        let keys =
            databases.filter_map(|(_, facts)| facts.strip_prefix("keys=")?.split(',').next()?.parse::<u64>().ok());
        let memory = match number("maxmemory") {
            0 => Measure::Bytes(number("used_memory")),
            most => Measure::BytesOf(number("used_memory"), most),
        };
        let clients = match number("maxclients") {
            // Only Redis 7 and later tell it here.
            0 => Measure::Count(number("connected_clients")),
            most => Measure::CountOf(number("connected_clients"), most),
        };
        let role = if text("role") == "master" { "Primary" } else { "Replica" };
        let mut facts = vec![
            fact("Version", Measure::Text(text("redis_version").into())),
            fact("Running for", Measure::Seconds(number("uptime_in_seconds"))),
            fact("Role", Measure::Text(role.into())),
            fact("Keys", Measure::Count(keys.sum())),
            fact("Memory", memory),
            fact("Peak Memory", Measure::Bytes(number("used_memory_peak"))),
            fact("Clients", clients),
            fact("Blocked Clients", Measure::Count(number("blocked_clients"))),
            fact("Commands per Second", Measure::Total(number("total_commands_processed"))),
        ];
        facts.extend(share(number("keyspace_hits"), number("keyspace_misses")).map(|hits| fact("Key Hits", hits)));
        facts.push(fact("Evicted Keys", Measure::Count(number("evicted_keys"))));
        let clients = StatusList { name: "Clients", rows: self.clients().await, stops: &[Stop::Session] };
        let commands = StatusList { name: "Slow Commands", rows: self.slow_commands().await, stops: &[] };
        Ok(ServerStatus { facts, lists: vec![clients, commands] })
    }

    /// Returns `false` if there is no such client any more.
    pub async fn kill(&mut self, command: &str) -> Result<bool> {
        let command: Vec<&str> = command.split(' ').collect();
        Ok(self.call(&command).await?.into_text() != "0")
    }

    pub async fn clients(&mut self) -> Result<ResultSet> {
        const PARTS: [(&str, &str, ValueKind); 9] = [
            ("id", "id", ValueKind::Number),
            ("addr", "client", ValueKind::Text),
            ("name", "name", ValueKind::Text),
            ("user", "user", ValueKind::Text),
            ("flags", "type", ValueKind::Text),
            ("db", "database", ValueKind::Number),
            ("cmd", "last command", ValueKind::Text),
            ("idle", "idle seconds", ValueKind::Number),
            ("age", "age seconds", ValueKind::Number),
        ];
        let report = self.call(&["CLIENT", "LIST"]).await?.into_text();
        // This connection only exists to read the list, so it is not a part of it.
        let own = self.call(&["CLIENT", "ID"]).await.map(Reply::into_text).unwrap_or_default();
        let row = |line: &str| {
            let mut parts: HashMap<&str, &str> = line.split(' ').filter_map(|part| part.split_once('=')).collect();
            if parts.get("id") == Some(&&*own) {
                return None;
            }
            if let Some(flags) = parts.get_mut("flags") {
                *flags = match *flags {
                    flags if flags.contains('M') => "primary",
                    flags if flags.contains('S') => "replica",
                    flags if flags.contains('P') => "subscriber",
                    _ => "client",
                };
            }
            let cell = |(name, _, kind)| match (parts.get(name), kind) {
                (None | Some(&""), _) => Value::Null,
                (Some(text), ValueKind::Number) => Value::Number((*text).to_owned()),
                // Commands of two words have this between them.
                (Some(text), _) if name == "cmd" => Value::Text(text.replace('|', " ")),
                (Some(text), _) => Value::Text((*text).to_owned()),
            };
            Some(PARTS.map(cell).to_vec())
        };
        let columns = PARTS.map(|(_, name, kind)| column(name, kind)).to_vec();
        Ok(ResultSet { columns, rows: report.lines().filter_map(row).collect(), ..ResultSet::default() })
    }

    async fn slow_commands(&mut self) -> Result<ResultSet> {
        // The clock of the server can differ from ours.
        let now = self.call(&["TIME"]).await?.into_list().into_iter().next().map(Reply::into_text);
        let now = now.and_then(|now| now.parse::<u64>().ok()).unwrap_or_default();
        let entries = self.call(&["SLOWLOG", "GET", MAX_COMMANDS]).await?.into_list();
        let row = |entry: Reply| {
            let mut parts = entry.into_list().into_iter().skip(1);
            let mut number = || parts.next().and_then(|part| part.into_text().parse::<u64>().ok()).unwrap_or_default();
            let (at, micros) = (number(), number());
            let command = parts.next().map(Reply::into_list).unwrap_or_default();
            let command: Vec<String> = command.into_iter().map(Reply::into_text).collect();
            let ago = Value::Number(now.saturating_sub(at).to_string());
            let mut row = vec![ago, Value::Number((micros as f64 / 1000.).to_string()), Value::Text(command.join(" "))];
            // Older servers do not tell who it was.
            row.push(parts.next().map_or(Value::Null, rows::cell));
            row
        };
        let columns = vec![
            column("seconds ago", ValueKind::Number),
            column("ms", ValueKind::Number),
            column("command", ValueKind::Text),
            column("client", ValueKind::Text),
        ];
        Ok(ResultSet { columns, rows: entries.into_iter().map(row).collect(), ..ResultSet::default() })
    }
}
