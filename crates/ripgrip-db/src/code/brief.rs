//! Which tables a text needs more of than their names.

use std::collections::{BTreeSet, HashSet};

use ripgrip_sql::{TokenKind, tokenize, unquote};

use crate::{Catalog, Engine};

/// The [brief](crate::Table::is_brief) tables that the text names, each with its schema. A column with the name of a
/// table counts as well, as finding that out would take the columns.
pub fn brief_tables(catalog: &Catalog, engine: Engine, text: &str) -> BTreeSet<(String, String)> {
    let brief: HashSet<String> = catalog.brief_tables().map(|(_, table)| table.name.to_lowercase()).collect();
    if brief.is_empty() {
        return BTreeSet::new();
    }
    let mut named = HashSet::new();
    let (mut before, mut dot): (Option<String>, bool) = (None, false);
    for token in tokenize(text, engine.dialect()).iter().filter(|token| !token.is_trivia()) {
        let word = &text[token.range()];
        match token.kind {
            // A keyword can be a name too, as in `SELECT * FROM user`.
            TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Keyword => {
                let name = unquote(word);
                let schema = before.take().filter(|_| dot);
                if brief.contains(&name.to_lowercase()) {
                    named.insert((schema, name.clone()));
                }
                before = Some(name);
                dot = false;
            }
            _ => {
                dot = word == ".";
                before = before.filter(|_| dot);
            }
        }
    }
    let known = |(schema, name): &(Option<String>, String)| {
        // `db.orders` of MongoDB names no schema.
        let found = catalog.table(schema.as_deref(), name).or_else(|| catalog.table(None, name));
        found.filter(|(_, table)| table.is_brief).map(|(schema, table)| (schema.name.clone(), table.name.clone()))
    };
    named.iter().filter_map(known).collect()
}
