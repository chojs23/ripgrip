//! Cells on the clipboard, in the form that spreadsheets use: a tab between two cells, and a line for
//! each row.

use std::borrow::Cow;

/// Rows of cells. Only cells of this app can say that they are NULL, which is `None`.
pub type Block = Vec<Vec<Option<String>>>;

/// A cell with a tab or a line break stands in quotes, or it would fall apart. A single cell has
/// nothing around it, and stays as it is.
pub fn write(block: &Block) -> String {
    if let [row] = &block[..]
        && let [cell] = &row[..]
    {
        return cell.clone().unwrap_or_default();
    }
    let line = |row: &Vec<Option<String>>| {
        let cells: Vec<_> = row.iter().map(|cell| quoted(cell.as_deref().unwrap_or_default())).collect();
        cells.join("\t")
    };
    block.iter().map(line).collect::<Vec<_>>().join("\n")
}

fn quoted(cell: &str) -> Cow<'_, str> {
    if needs_quotes(cell) { format!("\"{}\"", cell.replace('"', "\"\"")).into() } else { cell.into() }
}

fn needs_quotes(cell: &str) -> bool {
    cell.contains(['\t', '\n', '\r'])
}

pub fn read(text: &str) -> Block {
    // Spreadsheets also end the last row.
    let mut rest = text.strip_suffix('\n').map_or(text, |text| text.strip_suffix('\r').unwrap_or(text));
    if text.is_empty() {
        return Block::new();
    }
    let mut block = vec![Vec::new()];
    loop {
        let (cell, length) = first_cell(rest);
        block.last_mut().expect("there is always a row").push(Some(cell.into_owned()));
        rest = &rest[length..];
        if let Some(next) = rest.strip_prefix('\t') {
            rest = next;
        } else if let Some(next) = rest.strip_prefix("\r\n").or_else(|| rest.strip_prefix(['\n', '\r'])) {
            rest = next;
            block.push(Vec::new());
        } else {
            return block;
        }
    }
}

/// The first cell, and how much of the text it takes.
fn first_cell(text: &str) -> (Cow<'_, str>, usize) {
    if let Some(end) = end_of_quotes(text) {
        let cell = text[1..end].replace("\"\"", "\"");
        // Nobody puts other cells in quotes, so those quotes belong to the value.
        if needs_quotes(&cell) {
            return (cell.into(), end + 1);
        }
    }
    let end = text.find(['\t', '\n', '\r']).unwrap_or(text.len());
    (text[..end].into(), end)
}

/// Where the quote is that ends the cell, if it starts with one.
fn end_of_quotes(text: &str) -> Option<usize> {
    let mut from = text.strip_prefix('"').map(|_| 1)?;
    loop {
        let quote = from + text[from..].find('"')?;
        match text.as_bytes().get(quote + 1) {
            Some(b'"') => from = quote + 2,
            None | Some(b'\t' | b'\n' | b'\r') => return Some(quote),
            Some(_) => return None,
        }
    }
}

/// Repeats the cells until they fill this many rows and columns, if that comes out even.
pub fn fill(block: Block, rows: usize, columns: usize) -> Block {
    let times = |wanted: usize, there: usize| {
        if wanted > there && there > 0 && wanted.is_multiple_of(there) { wanted / there } else { 1 }
    };
    let down = times(rows, block.len());
    let wide = block.into_iter().map(|row| {
        let across = times(columns, row.len());
        [row].iter().cycle().take(across).flatten().cloned().collect()
    });
    let wide: Block = wide.collect();
    let count = wide.len() * down;
    wide.iter().cycle().take(count).cloned().collect()
}

/// Turns lines of cells into columns.
pub fn turn(block: &Block) -> Block {
    let columns = block.iter().map(Vec::len).max().unwrap_or(0);
    let cell = |row: &Vec<Option<String>>, column: usize| row.get(column).cloned().unwrap_or(Some(String::new()));
    (0..columns).map(|column| block.iter().map(|row| cell(row, column)).collect()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_a_spreadsheet_copies() {
        let some = |rows: &[&[&str]]| -> Block {
            rows.iter().map(|row| row.iter().map(|cell| Some((*cell).to_owned())).collect()).collect()
        };
        assert_eq!(read("1\tAda\r\n2\tBen\r\n"), some(&[&["1", "Ada"], &["2", "Ben"]]));
        assert_eq!(read("\"two\nlines, \"\"both\"\"\"\tnext"), some(&[&["two\nlines, \"both\"", "next"]]));
        assert_eq!(read("\"a name\"\t{\"a\": 1}\n"), some(&[&["\"a name\"", "{\"a\": 1}"]]));
        let block = some(&[&["a\tb", ""], &["\"", "c\n"]]);
        assert_eq!(read(&write(&block)), block);
    }

    #[test]
    fn repeats_cells_that_fit_into_the_selection() {
        let cell = |text: &str| Some(text.to_owned());
        assert_eq!(fill(vec![vec![cell("a")]], 2, 2), vec![vec![cell("a"); 2]; 2]);
        assert_eq!(fill(vec![vec![cell("a")], vec![cell("b")]], 3, 1).len(), 2);
    }
}
