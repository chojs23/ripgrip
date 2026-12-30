//! Asks Redis how it is doing.

use std::collections::HashMap;

use super::{
    Connection,
    cluster::Cluster,
    protocol::Reply,
    rows::{self, column},
};
use crate::{
    Result, ResultSet, Value, ValueKind,
    status::{Measure, ServerStatus, StatusList, Stop, fact, share},
    ways::Place,
};

/// The answer to `INFO`.
struct Info<'a>(HashMap<&'a str, &'a str>);

impl<'a> Info<'a> {
    fn read(report: &'a str) -> Self {
        Self(report.lines().filter_map(|line| line.trim_end().split_once(':')).collect())
    }

    fn text(&self, name: &str) -> &'a str {
        self.0.get(name).copied().unwrap_or_default()
    }

    fn number(&self, name: &str) -> u64 {
        self.text(name).parse().unwrap_or_default()
    }

    fn keys(&self) -> u64 {
        // One line for each database, such as `db0:keys=4,expires=0`.
        let databases = self.0.iter().filter(|(name, _)| {
            name.strip_prefix("db").is_some_and(|number| number.bytes().all(|byte| byte.is_ascii_digit()))
        });
        databases.filter_map(|(_, facts)| facts.strip_prefix("keys=")?.split(',').next()?.parse::<u64>().ok()).sum()
    }
}

/// How a list names a server of a cluster.
fn name((host, port): &Place) -> String {
    format!("{host}:{port}")
}

/// How many slow commands to show. A server keeps 128, if nobody has changed that.
const MAX_COMMANDS: &str = "128";

impl Connection {
    pub async fn version(&mut self) -> Result<String> {
        let report = self.call(&["INFO", "server"]).await?.into_text();
        let version = report.lines().find_map(|line| line.strip_prefix("redis_version:"));
        Ok(version.unwrap_or_default().trim_end().to_owned())
    }

    pub async fn status(&mut self) -> Result<ServerStatus> {
        let reports = self.ask_all(&["INFO"]).await?.into_iter().map(|(_, report)| report.into_text());
        let reports: Vec<String> = reports.collect();
        let infos: Vec<Info> = reports.iter().map(|report| Info::read(report)).collect();
        let is_cluster = self.cluster.is_some();
        let sum = |name: &str| infos.iter().map(|info| info.number(name)).sum::<u64>();
        // Without a limit on one of them, there is none for all.
        let limit = |name: &str| if infos.iter().any(|info| info.number(name) == 0) { 0 } else { sum(name) };
        let first = |name: &str| infos.first().map(|info| info.text(name)).unwrap_or_default();
        let memory = match limit("maxmemory") {
            0 => Measure::Bytes(sum("used_memory")),
            most => Measure::BytesOf(sum("used_memory"), most),
        };
        let clients = match limit("maxclients") {
            // Only Redis 7 and later tell it here.
            0 => Measure::Count(sum("connected_clients")),
            most => Measure::CountOf(sum("connected_clients"), most),
        };
        let role = match first("role") {
            _ if is_cluster => "Cluster",
            "master" => "Primary",
            _ => "Replica",
        };
        let mut facts = vec![
            fact("Version", Measure::Text(first("redis_version").into())),
            fact("Running for", Measure::Seconds(first("uptime_in_seconds").parse().unwrap_or_default())),
            fact("Role", Measure::Text(role.into())),
            fact("Keys", Measure::Count(infos.iter().map(Info::keys).sum())),
            fact("Memory", memory),
            fact("Peak Memory", Measure::Bytes(sum("used_memory_peak"))),
            fact("Clients", clients),
            fact("Blocked Clients", Measure::Count(sum("blocked_clients"))),
            fact("Commands per Second", Measure::Total(sum("total_commands_processed"))),
        ];
        // The servers have not started at the same time. The list of them has the time of each.
        facts.retain(|fact| !is_cluster || fact.name != "Running for");
        facts.extend(share(sum("keyspace_hits"), sum("keyspace_misses")).map(|hits| fact("Key Hits", hits)));
        facts.push(fact("Evicted Keys", Measure::Count(sum("evicted_keys"))));
        let mut lists = Vec::new();
        if is_cluster {
            lists.push(StatusList { name: "Servers", rows: Ok(self.servers().await), stops: &[] });
        }
        lists.push(StatusList { name: "Clients", rows: self.clients().await, stops: &[Stop::Session] });
        lists.push(StatusList { name: "Slow Commands", rows: self.slow_commands().await, stops: &[] });
        Ok(ServerStatus { facts, lists })
    }

    /// The servers of a cluster, also those that only have copies.
    async fn servers(&mut self) -> ResultSet {
        let nodes = self.cluster.iter().flat_map(Cluster::nodes);
        let nodes: Vec<_> = nodes.map(|(node, is_primary, slots)| (node.place.clone(), is_primary, slots)).collect();
        let mut rows = Vec::with_capacity(nodes.len());
        for (place, is_primary, slots) in nodes {
            let role = if is_primary { "primary" } else { "replica" };
            let mut row = vec![Value::Text(name(&place)), Value::Text(role.into()), Value::Text(slots)];
            match self.ask_one(&place, &["INFO"]).await.map(Reply::into_text) {
                Ok(report) => {
                    let info = Info::read(&report);
                    let megabytes = info.number("used_memory") as f64 / 1_048_576.;
                    row.push(Value::Number(info.keys().to_string()));
                    row.push(Value::Number(format!("{megabytes:.1}")));
                    let others = ["connected_clients", "uptime_in_seconds"].map(|name| info.number(name).to_string());
                    row.extend(others.map(Value::Number));
                    row.push(Value::Null);
                }
                Err(error) => {
                    row.extend([Value::Null, Value::Null, Value::Null, Value::Null, Value::Text(error.message)]);
                }
            }
            rows.push(row);
        }
        let mut columns = vec![
            column("server", ValueKind::Text),
            column("role", ValueKind::Text),
            column("slots", ValueKind::Text),
            column("keys", ValueKind::Number),
            column("memory MB", ValueKind::Number),
            column("clients", ValueKind::Number),
            column("uptime seconds", ValueKind::Number),
            column("problem", ValueKind::Text),
        ];
        // Usually, all of them answer.
        if rows.iter().all(|row| row.last() == Some(&Value::Null)) {
            columns.pop();
            rows.iter_mut().for_each(|row| _ = row.pop());
        }
        ResultSet { columns, rows, ..ResultSet::default() }
    }

    /// Returns `false` if there is no such client any more.
    pub async fn kill(&mut self, command: &str, server: Option<&str>) -> Result<bool> {
        let command: Vec<&str> = command.split(' ').collect();
        let mut places = self.cluster.iter().flat_map(Cluster::nodes).map(|(node, ..)| node.place.clone());
        let place = places.find(|place| Some(name(place).as_str()) == server);
        let place = place.unwrap_or_else(|| self.home.clone());
        Ok(self.ask_one(&place, &command).await?.into_text() != "0")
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
        let reports = self.ask_all(&["CLIENT", "LIST"]).await?;
        // These connections only exist to read the list, so they are not a part of it.
        let own = self.ask_all(&["CLIENT", "ID"]).await.unwrap_or_default();
        let own: Vec<String> = own.into_iter().map(|(_, id)| id.into_text()).collect();
        let is_cluster = self.cluster.is_some();
        let row = |line: &str, own: &str, server: &str| {
            let mut parts: HashMap<&str, &str> = line.split(' ').filter_map(|part| part.split_once('=')).collect();
            if parts.get("id") == Some(&own) {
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
            let mut cells = PARTS.map(cell).to_vec();
            cells.extend(is_cluster.then(|| Value::Text(server.to_owned())));
            Some(cells)
        };
        let mut columns = PARTS.map(|(_, name, kind)| column(name, kind)).to_vec();
        columns.extend(is_cluster.then(|| column("server", ValueKind::Text)));
        let mut rows = Vec::new();
        for (at, (place, report)) in reports.into_iter().enumerate() {
            let own = own.get(at).map(String::as_str).unwrap_or_default();
            rows.extend(report.into_text().lines().filter_map(|line| row(line, own, &name(&place))));
        }
        Ok(ResultSet { columns, rows, ..ResultSet::default() })
    }

    async fn slow_commands(&mut self) -> Result<ResultSet> {
        // The clocks of the servers can differ from ours.
        let clocks = self.ask_all(&["TIME"]).await?.into_iter();
        let clocks = clocks.map(|(_, now)| now.into_list().into_iter().next().map(Reply::into_text));
        let clocks: Vec<u64> = clocks.map(|now| now.and_then(|now| now.parse().ok()).unwrap_or_default()).collect();
        let entries = self.ask_all(&["SLOWLOG", "GET", MAX_COMMANDS]).await?;
        let is_cluster = self.cluster.is_some();
        let row = |entry: Reply, now: u64, server: &str| {
            let mut parts = entry.into_list().into_iter().skip(1);
            let mut number = || parts.next().and_then(|part| part.into_text().parse::<u64>().ok()).unwrap_or_default();
            let (at, micros) = (number(), number());
            let command = parts.next().map(Reply::into_list).unwrap_or_default();
            let command: Vec<String> = command.into_iter().map(Reply::into_text).collect();
            let ago = Value::Number(now.saturating_sub(at).to_string());
            let mut row = vec![ago, Value::Number((micros as f64 / 1000.).to_string()), Value::Text(command.join(" "))];
            // Older servers do not tell who it was.
            row.push(parts.next().map_or(Value::Null, rows::cell));
            row.extend(is_cluster.then(|| Value::Text(server.to_owned())));
            row
        };
        let mut columns = vec![
            column("seconds ago", ValueKind::Number),
            column("ms", ValueKind::Number),
            column("command", ValueKind::Text),
            column("client", ValueKind::Text),
        ];
        columns.extend(is_cluster.then(|| column("server", ValueKind::Text)));
        let mut rows = Vec::new();
        for ((place, entries), now) in entries.into_iter().zip(clocks) {
            rows.extend(entries.into_list().into_iter().map(|entry| row(entry, now, &name(&place))));
        }
        Ok(ResultSet { columns, rows, ..ResultSet::default() })
    }
}
