//! Writes a diagram as text for Mermaid. GitHub, GitLab and many wikis draw such a text by themselves.

use std::fmt::Write;

use super::{Diagram, Link, MAX_NAME, Row, TableBox, short};

pub fn write(diagram: &Diagram) -> String {
    let mut out = String::from("erDiagram\n");
    for table in &diagram.boxes {
        let _ = write_table(&mut out, table);
    }
    for link in &diagram.links {
        let _ = write_link(&mut out, diagram, link);
    }
    out
}

fn write_table(out: &mut String, table: &TableBox) -> std::fmt::Result {
    writeln!(out, "    {} {{", entity(table))?;
    for Row { name, type_name, is_primary, is_foreign } in &table.rows {
        let word = word(name);
        write!(out, "        {} {word}", type_word(type_name))?;
        out.push_str(match (is_primary, is_foreign) {
            (true, true) => " PK, FK",
            (true, false) => " PK",
            (false, true) => " FK",
            (false, false) => "",
        });
        if word != *name {
            write!(out, " {}", quoted(name))?;
        }
        out.push('\n');
    }
    out.push_str("    }\n");
    Ok(())
}

fn write_link(out: &mut String, diagram: &Diagram, link: &Link) -> std::fmt::Result {
    let rows = if link.is_single { "|o" } else { "}o" };
    let target = if link.is_optional { "o|" } else { "||" };
    // Mermaid has no other way to set it apart, as the picture does too.
    let line = if link.is_virtual { ".." } else { "--" };
    let (from, to) = (&diagram.boxes[link.from.0], &diagram.boxes[link.to.0]);
    writeln!(out, "    {} {rows}{line}{target} {} : {}", entity(from), entity(to), quoted(&link.name))
}

/// Always in quotes, as some words have a meaning in Mermaid.
fn entity(table: &TableBox) -> String {
    let is_home = table.title == short(&table.table, MAX_NAME);
    if is_home { quoted(&table.table) } else { quoted(&format!("{}.{}", table.schema, table.table)) }
}

/// There is no way to write these letters in quotes.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "'").replace(['%', '\\', '\n', '\r'], "_"))
}

/// Types and columns cannot be in quotes. They have to start with a letter, and not to look like a key.
fn word(text: &str) -> String {
    // Mermaid takes other letters only from `À` on, and so no `²`.
    let is_letter = |letter: char| letter.is_ascii_alphanumeric() || letter >= '\u{C0}' && letter.is_alphanumeric();
    let is_allowed = |letter: char| is_letter(letter) || "_-()[]".contains(letter);
    let parts = text.split(|letter: char| !is_allowed(letter)).filter(|part| !part.is_empty());
    let word = parts.collect::<Vec<_>>().join("_");
    // `pk-id` already looks like one.
    let start = word.split(|letter: char| !letter.is_ascii_alphanumeric() && letter != '_').next().unwrap_or_default();
    let is_key = ["PK", "FK", "UK"].iter().any(|key| start.eq_ignore_ascii_case(key));
    match word.chars().next() {
        Some(first) if !is_key && (first.is_alphabetic() || first == '_') => word,
        _ => format!("_{word}"),
    }
}

/// An enum lists its values in the type.
fn type_word(type_name: &str) -> String {
    let name = if type_name.contains('\'') { type_name.split('(').next().unwrap_or_default() } else { type_name };
    word(name.trim())
}
