//! Writes rows as HTML and XML.

use std::{fmt::Write as _, io};

use crate::{Column, Value, ValueKind};

/// `NULL` only comes from the style. So it is not part of what somebody copies from the page,
/// and is no text of the table.
const STYLE: &str = "\
body { font: 14px system-ui, sans-serif; margin: 24px; }
table { border-collapse: collapse; }
th, td { border: 1px solid #d0d0d0; padding: 4px 8px; text-align: left; vertical-align: top; }
th { background: #f2f2f2; position: sticky; top: 0; }
.number { text-align: right; }
.null::after { content: \"NULL\"; color: #999; }";

/// The part of a page before the table.
pub fn page_start(out: &mut impl io::Write, title: &str) -> io::Result<()> {
    let title = escaped(title);
    let head = format!("<meta charset=\"utf-8\">\n<title>{title}</title>\n<style>\n{STYLE}\n</style>");
    writeln!(out, "<!DOCTYPE html>\n<html>\n<head>\n{head}\n</head>\n<body>")
}

pub fn page_end(out: &mut impl io::Write) -> io::Result<()> {
    writeln!(out, "</body>\n</html>")
}

/// Without columns, the rows have no names above them.
pub fn html_head(out: &mut impl io::Write, columns: Option<&Vec<Column>>) -> io::Result<()> {
    writeln!(out, "<table>")?;
    if let Some(columns) = columns {
        let names: String = columns.iter().map(|column| format!("<th>{}</th>", escaped(&column.name))).collect();
        writeln!(out, "<thead>\n<tr>{names}</tr>\n</thead>")?;
    }
    writeln!(out, "<tbody>")
}

pub fn html_row(out: &mut impl io::Write, columns: &[Column], row: &[Value]) -> io::Result<()> {
    out.write_all(b"<tr>")?;
    for (column, value) in columns.iter().zip(row) {
        let class = match (value, column.kind) {
            (Value::Null, _) => " class=\"null\"",
            (Value::Number(_), _) | (_, ValueKind::Number) => " class=\"number\"",
            _ => "",
        };
        let text = escaped(&value.display().unwrap_or_default()).replace("&#10;", "<br>");
        write!(out, "<td{class}>{text}</td>")?;
    }
    writeln!(out, "</tr>")
}

pub fn html_end(out: &mut impl io::Write) -> io::Result<()> {
    writeln!(out, "</tbody>\n</table>")
}

/// The same elements that `mysql --xml` has, as other programs can read them.
pub fn xml_start(out: &mut impl io::Write) -> io::Result<()> {
    writeln!(out, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>")?;
    writeln!(out, "<resultset xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">")
}

pub fn xml_row(out: &mut impl io::Write, columns: &[Column], row: &[Value]) -> io::Result<()> {
    writeln!(out, "  <row>")?;
    for (column, value) in columns.iter().zip(row) {
        let name = escaped(&column.name);
        match value.display() {
            Some(text) => writeln!(out, "    <field name=\"{name}\">{}</field>", escaped(&text))?,
            None => writeln!(out, "    <field name=\"{name}\" xsi:nil=\"true\"/>")?,
        }
    }
    writeln!(out, "  </row>")
}

pub fn xml_end(out: &mut impl io::Write) -> io::Result<()> {
    writeln!(out, "</resultset>")
}

/// Fits between two tags and into an attribute.
fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => escaped += "&amp;",
            '<' => escaped += "&lt;",
            '>' => escaped += "&gt;",
            '"' => escaped += "&quot;",
            // Readers of XML would make other whitespace of them.
            '\n' | '\r' | '\t' => write!(escaped, "&#{};", u32::from(letter)).expect("a text takes everything"),
            // XML has no way to write these.
            '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => escaped.push(char::REPLACEMENT_CHARACTER),
            letter => escaped.push(letter),
        }
    }
    escaped
}
