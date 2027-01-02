//! Items as rows. Each of them can have other attributes, and other types in the same one.

use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufRead as _, BufReader, BufWriter, Seek as _, Write as _},
};

use serde::{Deserialize, Serialize};

use super::Sink;
use crate::{
    Column, Flow, Result, Value,
    document::{Node, attribute},
    shell,
};

/// An attribute of an item, or a field of a document.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cell {
    pub name: String,
    pub node: Node,
}

/// How a database looks at types.
#[derive(Clone, Copy)]
pub struct Types {
    of: fn(&Node) -> &'static str,
    /// The type of a column that has both. Empty if it has none.
    common: fn(&'static str, &'static str) -> &'static str,
    column: fn(&str, &str) -> Column,
    /// Fits a value into a column of this type.
    cell: fn(Node, &str) -> Value,
    /// The database sends the names in no order, so the columns go by name.
    sorts: bool,
}

pub const DYNAMODB: Types = Types {
    of: Node::type_name,
    common: |a, b| match (a, b) {
        _ if a == b => a,
        ("null", other) | (other, "null") => other,
        _ => "",
    },
    column: attribute,
    cell: |node, _| node.into(),
    sorts: true,
};

pub const MONGODB: Types =
    Types { of: shell::type_of, common: shell::common_type, column: shell::field, cell: shell::cell, sorts: false };

/// Keeps items until it is clear which columns they need.
pub struct Items {
    store: Store,
    pub count: usize,
    types: Types,
    /// Every name that some item has, in the order in which they came, with the type of its values.
    columns: Vec<(String, &'static str)>,
    places: HashMap<String, usize>,
    most_columns: usize,
    /// Some names came after there were too many of them.
    pub has_left_out: bool,
}

/// More of them fit on no screen. Some documents have IDs as names, so that a page would have a column for each user
/// and take gigabytes of memory.
pub const MOST_COLUMNS: usize = 1000;

enum Store {
    Memory(Vec<Vec<Cell>>),
    /// For a whole table, which can be larger than the memory. The system deletes the file with
    /// the last handle, so nothing stays behind.
    File(BufWriter<File>),
}

impl Items {
    pub fn in_memory(types: Types) -> Self {
        Self {
            store: Store::Memory(Vec::new()),
            count: 0,
            types,
            columns: Vec::new(),
            places: HashMap::new(),
            most_columns: usize::MAX,
            has_left_out: false,
        }
    }

    /// The same, but it leaves out names if there are too many of them to look at.
    pub fn of_page(types: Types) -> Self {
        Self { most_columns: MOST_COLUMNS, ..Self::in_memory(types) }
    }

    pub fn in_file(types: Types) -> Result<Self> {
        Ok(Self { store: Store::File(BufWriter::new(tempfile::tempfile()?)), ..Self::in_memory(types) })
    }

    pub fn push(&mut self, mut item: Vec<Cell>) -> Result<()> {
        for cell in &item {
            let new = (self.types.of)(&cell.node);
            match self.places.get(&cell.name) {
                Some(&place) => {
                    let known = &mut self.columns[place].1;
                    // Once the items differ in it, this stays so.
                    if !known.is_empty() {
                        *known = (self.types.common)(known, new);
                    }
                }
                None if self.columns.len() == self.most_columns => self.has_left_out = true,
                None => {
                    self.places.insert(cell.name.clone(), self.columns.len());
                    self.columns.push((cell.name.clone(), new));
                }
            }
        }
        if self.has_left_out {
            item.retain(|cell| self.places.contains_key(&cell.name));
        }
        self.count += 1;
        match &mut self.store {
            Store::Memory(items) => items.push(item),
            Store::File(file) => {
                serde_json::to_writer(&mut *file, &item)?;
                file.write_all(b"\n")?;
            }
        }
        Ok(())
    }

    /// Hands everything on. The columns in `first` come before all others.
    pub fn pass(self, first: &[String], sink: &mut dyn Sink) -> Result<()> {
        let is_empty = self.count == 0;
        let first = first.iter().filter(|name| is_empty || self.places.contains_key(*name));
        let (mut columns, mut known): (Vec<(&str, &'static str)>, _) = (Vec::new(), HashSet::new());
        let mut names: Vec<&String> = self.columns.iter().map(|(name, _)| name).collect();
        if self.types.sorts {
            names.sort();
        }
        for name in first.chain(names) {
            if known.insert(name) {
                let type_name = self.places.get(name).map_or("", |place| self.columns[*place].1);
                columns.push((name, type_name));
            }
        }
        sink.begin(columns.iter().map(|(name, type_name)| (self.types.column)(name, type_name)).collect())?;

        let places: HashMap<&str, usize> =
            columns.iter().enumerate().map(|(place, (name, _))| (*name, place)).collect();
        let mut pass = |item: Vec<Cell>| {
            let mut row = vec![Value::Null; places.len()];
            for cell in item {
                let place = places[cell.name.as_str()];
                row[place] = (self.types.cell)(cell.node, columns[place].1);
            }
            sink.row(row)
        };
        match self.store {
            Store::Memory(items) => {
                for item in items {
                    if pass(item)? == Flow::Stop {
                        break;
                    }
                }
            }
            Store::File(file) => {
                let mut file = file.into_inner().map_err(std::io::IntoInnerError::into_error)?;
                file.rewind()?;
                for line in BufReader::new(file).lines() {
                    let line = line?;
                    // A document can have 180 levels, and each of them takes several here.
                    let mut item = serde_json::Deserializer::from_str(&line);
                    item.disable_recursion_limit();
                    if pass(Vec::deserialize(&mut item)?)? == Flow::Stop {
                        break;
                    }
                }
            }
        }
        Ok(())
    }
}
