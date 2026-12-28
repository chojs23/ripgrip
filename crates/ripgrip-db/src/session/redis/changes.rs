//! Saves an edited value.
//!
//! A transaction of Redis cannot be undone: if one of its commands fails, the others still count.
//! So everything that can go wrong is looked at before. `WATCH` makes sure that nothing changes
//! between that look and the transaction.

use super::{Connection, browse::gone, protocol::Reply, rows};
use crate::{
    DbError, Result, Value,
    key_edit::{Arguments, KeyEdit, bytes},
    keys::KeyKind,
    session::maybe_saved,
};

/// Something that has to be true to save the changes.
struct Check {
    command: Arguments,
    /// `None` stands for no such part.
    expected: Option<String>,
    problem: String,
}

impl Connection {
    pub async fn change(&mut self, edit: &KeyEdit) -> Result<()> {
        if self.server.read_only {
            return Err(not_saved("this data source is read-only"));
        }
        let commands = edit.commands().map_err(DbError::query)?;
        self.reader = None;
        self.call(&[b"WATCH", edit.key.as_slice()]).await?;
        match self.check_changes(edit, commands).await {
            Ok(commands) => self.transact(commands).await.map(|_| ()),
            Err(error) => {
                let _ = self.call(&["UNWATCH"]).await;
                Err(error)
            }
        }
    }

    /// Runs commands that make a key, unless there is one of this name.
    pub async fn make(&mut self, name: &[u8], commands: &[String]) -> Result<()> {
        let mut packet = Vec::with_capacity(commands.len());
        for command in commands {
            packet.push(self.read(command).await?);
        }
        self.reader = None;
        self.call(&[b"WATCH", name]).await?;
        if self.call(&[b"EXISTS", name]).await?.into_text() != "0" {
            self.call(&["UNWATCH"]).await?;
            return Err(not_saved(&format!("{} exists already", String::from_utf8_lossy(name))));
        }
        // Each of these says how much it has done. A copy of a key that is gone is nothing.
        let is_nothing = |reply: &Reply| *reply == Reply::Number("0".into());
        if self.transact(packet).await?.iter().any(is_nothing) { Err(gone()) } else { Ok(()) }
    }

    /// Runs commands as one, if no key has changed since `WATCH`. Returns their replies.
    async fn transact(&mut self, mut packet: Vec<Arguments>) -> Result<Vec<Reply>> {
        packet.insert(0, vec![b"MULTI".to_vec()]);
        packet.push(vec![b"EXEC".to_vec()]);
        let mut replies = self.send(&packet).await.map_err(maybe_saved)?;
        let results = replies.pop().unwrap_or(Reply::Nil);
        // One of these makes the server forget the whole transaction.
        for reply in replies {
            reply.accepted().map_err(|error| not_saved(&error.message))?;
        }
        if results == Reply::Nil {
            return Err(not_saved("the key has changed in this moment. Try it again"));
        }
        let results = results.accepted()?.into_list().into_iter().map(Reply::accepted);
        let failed = |error: DbError| DbError::query(format!("Not everything was saved: {}", error.message));
        results.collect::<Result<_>>().map_err(failed)
    }

    /// Compares the key with what was loaded. Returns the commands to run.
    async fn check_changes(&mut self, edit: &KeyEdit, mut commands: Vec<Arguments>) -> Result<Vec<Arguments>> {
        let key = edit.key.as_slice();
        let kind = self.call(&[b"TYPE", key]).await?.into_text();
        if kind == "none" {
            return Err(gone());
        }
        if kind != edit.kind.type_name() {
            return Err(not_saved(&format!("the key is a {kind} now")));
        }
        let checks = checks(edit);
        let packet: Vec<Arguments> = checks.iter().map(|check| check.command.clone()).collect();
        for (check, reply) in checks.iter().zip(self.send(&packet).await?) {
            if rows::cell(reply.accepted()?).display() != check.expected {
                return Err(not_saved(&check.problem));
            }
        }

        // `KEEPTTL` is as new as the protocol.
        let is_modern = self.stream.as_ref().is_some_and(|stream| stream.is_modern);
        if edit.kind == KeyKind::String && !is_modern {
            let rest = self.call(&[b"PTTL", key]).await?.into_text();
            for command in &mut commands {
                command.pop();
                if rest.parse::<i64>().is_ok_and(|rest| rest > 0) {
                    command.extend([b"PX".to_vec(), rest.clone().into_bytes()]);
                }
            }
        }
        if edit.kind == KeyKind::Hash {
            commands.extend(self.field_times(edit).await?);
        }
        Ok(commands)
    }

    /// A new value of a field makes Redis forget when the field expires. This sets it again.
    async fn field_times(&mut self, edit: &KeyEdit) -> Result<Vec<Arguments>> {
        let kept = edit.changes.iter().filter_map(|change| Some((change.old.as_ref()?, change.new.as_ref()?)));
        let fields: Vec<_> = kept.map(|(old, new)| (bytes(&old[0]), bytes(&new[0]))).collect();
        let about = |command: &str, more: &[&[u8]], field: &[u8]| -> Arguments {
            let start = [command.as_bytes(), &edit.key].into_iter().chain(more.iter().copied());
            start.chain([b"FIELDS".as_slice(), b"1", field]).map(<[u8]>::to_vec).collect()
        };
        let packet: Vec<Arguments> = fields.iter().map(|(old, _)| about("HPEXPIRETIME", &[], old)).collect();
        let replies = self.send(&packet).await?;
        let times = replies.into_iter().zip(&fields).filter_map(|(reply, (_, new))| {
            // Servers before Redis 7.4 refuse the question, and have no such times either.
            let time = reply.accepted().ok()?.into_list().into_iter().next()?.into_text();
            time.parse::<i64>().is_ok_and(|time| time > 0).then(|| about("HPEXPIREAT", &[time.as_bytes()], new))
        });
        Ok(times.collect())
    }
}

fn checks(edit: &KeyEdit) -> Vec<Check> {
    let command = |name: &str, argument: Option<&Value>| -> Arguments {
        [name.as_bytes().to_vec(), edit.key.clone()].into_iter().chain(argument.map(bytes)).collect()
    };
    let shown = |value: &Value| value.display().unwrap_or_default();
    let old_rows = || edit.changes.iter().filter_map(|change| change.old.as_deref());
    let mut checks = Vec::new();
    for row in old_rows() {
        let (command, expected, name) = match (edit.kind, row) {
            (KeyKind::String, [value]) => (command("GET", None), value.display(), "the value".into()),
            (KeyKind::Json, [value]) => (command("JSON.GET", None), value.display(), "the value".into()),
            (KeyKind::Hash, [field, value]) => (command("HGET", Some(field)), value.display(), shown(field)),
            (KeyKind::List, [index, value]) => {
                (command("LINDEX", Some(index)), value.display(), format!("number {}", shown(index)))
            }
            (KeyKind::Set, [member]) => (command("SISMEMBER", Some(member)), Some("1".into()), shown(member)),
            (KeyKind::SortedSet, [member, score]) => (command("ZSCORE", Some(member)), score.display(), shown(member)),
            _ => continue,
        };
        let problem = format!("{name} has changed since it was loaded. Reload to see it");
        checks.push(Check { command, expected, problem });
    }
    let (ask, no) = match edit.kind {
        KeyKind::Hash => ("HEXISTS", Some("0".to_owned())),
        KeyKind::Set => ("SISMEMBER", Some("0".to_owned())),
        KeyKind::SortedSet => ("ZSCORE", None),
        _ => return checks,
    };
    for name in edit.changes.iter().filter_map(|change| Some(&change.new.as_ref()?[0])) {
        if !old_rows().any(|row| row[0] == *name) {
            let problem = format!("{} is already in this key", shown(name));
            checks.push(Check { command: command(ask, Some(name)), expected: no.clone(), problem });
        }
    }
    checks
}

fn not_saved(reason: &str) -> DbError {
    DbError::query(format!("Nothing was saved: {reason}"))
}
