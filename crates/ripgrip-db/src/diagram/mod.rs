//! Tables as boxes, and the foreign keys between them as lines.
//!
//! All sizes are in pixels at a zoom of 100%. Whoever draws a diagram uses the constants
//! here, so that the texts fit into the boxes.

mod layout;
mod mermaid;
mod svg;

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use unicode_width::UnicodeWidthStr as _;

use crate::{Catalog, ForeignKey, Table};

use layout::{Edge, arrange};

pub const TITLE_HEIGHT: f32 = 28.;
pub const ROW_HEIGHT: f32 = 20.;
pub const PADDING: f32 = 10.;
/// Room for the mark of a key in front of a column.
pub const MARK_WIDTH: f32 = 18.;
pub const TEXT_SIZE: f32 = 12.;
/// For a code font. Every glyph of JetBrains Mono is 0.6 em wide, as in most others.
pub const GLYPH_WIDTH: f32 = TEXT_SIZE * 0.6;
/// The length of the arrow at the end of a line.
pub const ARROW: f32 = 9.;

/// An enum can list hundreds of values in its type.
const MAX_TYPE: usize = 24;
const MAX_NAME: usize = 48;

/// Which tables to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scope {
    /// All tables of a schema, and those in other schemas that they refer to.
    Schema(String),
    /// A table, the ones that it refers to, and the ones that refer to it.
    Table { schema: String, table: String },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Diagram {
    pub boxes: Vec<TableBox>,
    pub links: Vec<Link>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TableBox {
    pub schema: String,
    pub table: String,
    /// Names the schema too if it is not the one of the diagram.
    pub title: String,
    pub rows: Vec<Row>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// The user has put it here.
    pub is_moved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub type_name: String,
    pub is_primary: bool,
    pub is_foreign: bool,
}

impl Row {
    /// The name and the type, as far as there is room for them in a box.
    pub fn labels(&self) -> (String, String) {
        (short(&self.name, MAX_NAME), short(&self.type_name, MAX_TYPE))
    }
}

/// A foreign key. It leads from the table that has it to the one it refers to.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub name: String,
    /// Positions in [`Diagram::boxes`], each with the one of the first column in there.
    pub from: (usize, usize),
    pub to: (usize, usize),
    /// The database does not have it.
    pub is_virtual: bool,
    /// A row can also refer to nothing.
    pub is_optional: bool,
    /// At most one row refers to another.
    pub is_single: bool,
    /// Points on the way that keep the line off other boxes.
    way: Vec<Point>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// A line through these points, which leaves and reaches each of them horizontally.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub points: Vec<Point>,
    /// Where the arrow points to. It starts at the last of the points.
    pub tip: Point,
}

impl Line {
    /// Cubic curves from one point to the next: the two control points, and the end.
    pub fn curves(&self) -> impl Iterator<Item = [Point; 3]> {
        self.points.windows(2).filter(|pair| pair[0] != pair[1]).map(|pair| {
            let (from, to) = (pair[0], pair[1]);
            // A line that starts and ends on the same side of two boxes goes around.
            let bend = if from.x == to.x { 40. + (to.y - from.y).abs() / 8. } else { (to.x - from.x) / 2. };
            let end = if from.x == to.x { to.x + bend } else { to.x - bend };
            [Point { x: from.x + bend, y: from.y }, Point { x: end, y: to.y }, to]
        })
    }
}

impl TableBox {
    fn new(schema: &str, table: &Table, title: String, rows: Vec<Row>) -> Self {
        // A letter of Korean, Chinese or Japanese is about as wide as two others.
        let row = |row: &Row| {
            let (name, type_name) = row.labels();
            name.width() + type_name.width() + 2
        };
        let widest = rows.iter().map(row).max().unwrap_or(0) as f32 * GLYPH_WIDTH + MARK_WIDTH;
        let title_width = title.width() as f32 * GLYPH_WIDTH;
        Self {
            schema: schema.to_owned(),
            table: table.name.clone(),
            x: 0.,
            y: 0.,
            width: (widest.max(title_width) + 2. * PADDING).ceil().max(120.),
            height: TITLE_HEIGHT + rows.len() as f32 * ROW_HEIGHT + if rows.is_empty() { 0. } else { 4. },
            title,
            rows,
            is_moved: false,
        }
    }

    /// The height of a line to this column, from the top of the box.
    fn port(row: usize) -> f32 {
        TITLE_HEIGHT + (row as f32 + 0.5) * ROW_HEIGHT
    }

    fn right(&self) -> f32 {
        self.x + self.width
    }
}

impl Diagram {
    /// With `keys_only`, the boxes leave out the columns that are in no key.
    pub fn new(catalog: &Catalog, scope: &Scope, keys_only: bool) -> Self {
        let tables = chosen(catalog, scope);
        let positions: HashMap<(&str, &str), usize> =
            tables.iter().enumerate().map(|(index, (schema, table))| ((*schema, &*table.name), index)).collect();
        let keys = tables.iter().enumerate().flat_map(|(from, (_, table))| {
            let target = |key: &ForeignKey| positions.get(&(&*key.target_schema, &*key.target_table)).copied();
            table.relations().filter_map(move |key| Some((from, target(key)?, key)))
        });
        let keys: Vec<(usize, usize, &ForeignKey)> = keys.collect();

        let mut linked = vec![BTreeSet::new(); tables.len()];
        for (from, to, key) in &keys {
            linked[*from].extend(key.columns.iter().map(String::as_str));
            linked[*to].extend(key.target_columns.iter().map(String::as_str));
        }
        let home = match scope {
            Scope::Schema(schema) | Scope::Table { schema, .. } => schema,
        };
        let boxes = tables.iter().zip(&linked).map(|((schema, table), linked)| {
            let name = if schema == home { table.name.clone() } else { format!("{schema}.{}", table.name) };
            let is_foreign = |name: &String| table.relations().any(|key| key.columns.contains(name));
            let columns = table.columns.iter();
            let shown = columns.filter(|c| !keys_only || c.primary_key || linked.contains(&*c.name));
            let rows = shown.map(|column| Row {
                name: column.name.clone(),
                type_name: column.type_name.clone(),
                is_primary: column.primary_key,
                is_foreign: is_foreign(&column.name),
            });
            TableBox::new(schema, table, short(&name, MAX_NAME), rows.collect())
        });
        let boxes: Vec<TableBox> = boxes.collect();
        // SQLite does not name the target columns if they are the primary key.
        let row = |index: usize, columns: &[String]| {
            let rows = &boxes[index].rows;
            let named = columns.first().and_then(|name| rows.iter().position(|row| row.name == *name));
            named.or_else(|| rows.iter().position(|row| row.is_primary)).unwrap_or(0)
        };
        let links = keys.iter().map(|(from, to, key)| Link {
            name: key.name.clone(),
            from: (*from, row(*from, &key.columns)),
            to: (*to, row(*to, &key.target_columns)),
            is_virtual: tables[*from].1.virtual_keys.contains(key),
            is_optional: tables[*from].1.columns.iter().any(|c| !c.not_null && key.columns.contains(&c.name)),
            is_single: is_unique(tables[*from].1, &key.columns),
            way: Vec::new(),
        });
        let links = links.collect();
        let mut diagram = Self { boxes, links };
        diagram.arrange();
        diagram
    }

    /// Puts every box back to where the automatic layout wants it.
    pub fn arrange(&mut self) {
        let sizes: Vec<(f32, f32)> = self.boxes.iter().map(|table| (table.width, table.height)).collect();
        let edges = self.links.iter().map(|link| Edge {
            child: link.from.0,
            parent: link.to.0,
            child_port: TableBox::port(link.from.1),
            parent_port: TableBox::port(link.to.1),
        });
        let arranged = arrange(&sizes, &edges.collect::<Vec<_>>());
        for (table, place) in self.boxes.iter_mut().zip(arranged.places) {
            (table.x, table.y, table.is_moved) = (place.x, place.y, false);
        }
        for (link, way) in self.links.iter_mut().zip(arranged.ways) {
            link.way = way;
        }
    }

    pub fn move_box(&mut self, index: usize, x: f32, y: f32) {
        let table = &mut self.boxes[index];
        (table.x, table.y, table.is_moved) = (x, y, true);
        // The way was found for the old place.
        let touched = self.links.iter_mut().filter(|link| link.from.0 == index || link.to.0 == index);
        touched.for_each(|link| link.way.clear());
    }

    /// After a change in the database, the boxes stay where the user has put them.
    pub fn keep_places(&mut self, old: &Diagram) {
        let moved: Vec<(usize, &TableBox)> = old
            .boxes
            .iter()
            .filter(|known| known.is_moved)
            .filter_map(|known| {
                let same = |table: &TableBox| (&table.schema, &table.table) == (&known.schema, &known.table);
                Some((self.boxes.iter().position(same)?, known))
            })
            .collect();
        for (index, known) in moved {
            self.move_box(index, known.x, known.y);
        }
    }

    /// The line of a foreign key, from the table that has it.
    pub fn line(&self, link: &Link) -> Line {
        let (from, to) = (&self.boxes[link.from.0], &self.boxes[link.to.0]);
        let start_y = from.y + TableBox::port(link.from.1).min(from.height);
        let end_y = to.y + TableBox::port(link.to.1).min(to.height);
        // Which sides of the boxes face each other? If none do, the line goes around on
        // the right.
        let (start_x, tip_x, side) = if to.right() + 2. * ARROW <= from.x {
            (from.x, to.right(), 1.)
        } else if from.right() + 2. * ARROW <= to.x {
            (from.right(), to.x, -1.)
        } else {
            let right = from.right().max(to.right());
            let tip = Point { x: to.right(), y: end_y };
            let points = vec![
                Point { x: from.right(), y: start_y },
                Point { x: right + ARROW, y: start_y },
                Point { x: right + ARROW, y: end_y },
                Point { x: to.right() + ARROW, y: end_y },
            ];
            return Line { points, tip };
        };
        let start = Point { x: start_x, y: start_y };
        let end = Point { x: tip_x + side * ARROW, y: end_y };
        let points = [start].into_iter().chain(link.way.iter().copied()).chain([end]).collect();
        Line { points, tip: Point { x: tip_x, y: end_y } }
    }

    /// The upper left corner, and the size.
    pub fn extent(&self) -> (Point, (f32, f32)) {
        let mut corners = [Point { x: f32::MAX, y: f32::MAX }, Point { x: f32::MIN, y: f32::MIN }];
        for table in &self.boxes {
            corners[0] = Point { x: corners[0].x.min(table.x), y: corners[0].y.min(table.y) };
            corners[1] = Point { x: corners[1].x.max(table.right()), y: corners[1].y.max(table.y + table.height) };
        }
        match self.boxes.is_empty() {
            true => (Point { x: 0., y: 0. }, (0., 0.)),
            false => (corners[0], (corners[1].x - corners[0].x, corners[1].y - corners[0].y)),
        }
    }

    /// A picture of the diagram, in the format of web browsers and drawing programs.
    pub fn to_svg(&self) -> String {
        svg::write(self)
    }

    /// For documents that draw a diagram from text.
    pub fn to_mermaid(&self) -> String {
        mermaid::write(self)
    }
}

/// Whether no two rows have the same values in these columns.
fn is_unique(table: &Table, columns: &[String]) -> bool {
    let has = |key: &mut dyn Iterator<Item = &String>| {
        let mut key = key.peekable();
        key.peek().is_some() && key.all(|name| columns.contains(name))
    };
    has(&mut table.columns.iter().filter(|column| column.primary_key).map(|column| &column.name))
        || table.indexes.iter().any(|index| index.unique && !index.partial && has(&mut index.columns.iter()))
}

/// The tables of the scope, with the names of their schemas. Views have no foreign keys.
fn chosen<'a>(catalog: &'a Catalog, scope: &Scope) -> Vec<(&'a str, &'a Table)> {
    let all = catalog.schemas.iter().flat_map(|schema| schema.tables.iter().map(|table| (&*schema.name, table)));
    let all: Vec<(&str, &Table)> = all.filter(|(_, table)| !table.kind.is_view()).collect();
    let is_target =
        |key: &ForeignKey, schema: &str, table: &str| (&*key.target_schema, &*key.target_table) == (schema, table);
    let is_in = |(schema, table): &(&str, &Table)| match scope {
        Scope::Schema(name) => schema == name,
        Scope::Table { schema: home, table: name } => (*schema, &*table.name) == (home, name),
    };
    let centre: Vec<&Table> = all.iter().filter(|table| is_in(table)).map(|(_, table)| *table).collect();
    let is_near = |(schema, table): &(&str, &Table)| {
        let is_parent = centre.iter().flat_map(|near| near.relations()).any(|key| is_target(key, schema, &table.name));
        let is_child = match scope {
            Scope::Schema(_) => false,
            Scope::Table { schema, table: name } => table.relations().any(|key| is_target(key, schema, name)),
        };
        is_parent || is_child
    };
    all.into_iter().filter(|table| is_in(table) || is_near(table)).collect()
}

fn short(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit { text.to_owned() } else { text.chars().take(limit - 1).chain(['…']).collect() }
}
