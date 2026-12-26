//! How wide the columns are.

use gpui_kit::{App, Pixels, px};
use ripgrip_db::{Column, Display, Value};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr as _};

use super::{GridModel, PADDING, cells::shown};
use crate::{
    settings::settings,
    theme::{code_glyph, zoom},
};

const MAX_AUTO_WIDTH: f32 = 320.;

/// What the widths of the columns depend on, apart from the values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Scale {
    /// The width of a letter.
    pub glyph: Pixels,
    pub zoom: f32,
    pub display: Display,
}

impl Scale {
    pub fn now(cx: &App) -> Self {
        Self { glyph: code_glyph(cx), zoom: zoom(cx), display: settings(cx).display }
    }

    pub fn pixels(self, length: f32) -> Pixels {
        px(length * self.zoom)
    }
}

/// Picks column widths from the header and the first rows.
pub(super) fn fit_widths(model: &impl GridModel, scale: Scale) -> Vec<Pixels> {
    let columns = model.columns().iter().enumerate();
    let width = |(index, column): (usize, &Column)| {
        let text_length = |value: &Value| {
            shown(model, value, index, scale.display).map_or_else(|| text_length(value), |text| text.width())
        };
        let length = |row: usize| {
            let replaced = model.replaced(row, index).map_or(0, |old| text_length(old) + 1);
            text_length(model.value(row, index)) + replaced
        };
        let cells = (0..model.row_count().min(100)).map(length).max().unwrap_or(0);
        // The header also holds the sort arrow and, for keys, an icon.
        let header = column.name.width() + 4;
        let width = scale.glyph * cells.max(header) as f32 + scale.pixels(2. * PADDING + 2.);
        width.clamp(scale.pixels(60.), scale.pixels(MAX_AUTO_WIDTH))
    };
    columns.map(width).collect()
}

/// Picks one width for all rows, when these stand next to each other.
pub(super) fn fit_rows(model: &impl GridModel, columns: &[usize], scale: Scale) -> Pixels {
    let length = |(row, column): (usize, usize)| {
        let value = model.value(row, column);
        shown(model, value, column, scale.display).map_or_else(|| text_length(value), |text| text.width())
    };
    let cells = (0..model.row_count().min(100)).flat_map(|row| columns.iter().map(move |column| (row, *column)));
    let width = scale.glyph * cells.map(length).max().unwrap_or(0) as f32 + scale.pixels(2. * PADDING + 2.);
    width.clamp(scale.pixels(60.), scale.pixels(MAX_AUTO_WIDTH))
}

/// Fits the names of the columns, when these stand in front of the lines.
pub(super) fn fit_names(model: &impl GridModel, columns: &[usize], scale: Scale) -> Pixels {
    // As in a header, with room for the sort arrow and an icon.
    let length = columns.iter().map(|column| model.columns()[*column].name.width() + 4).max().unwrap_or(0);
    let width = scale.glyph * length as f32 + scale.pixels(2. * PADDING + 2.);
    width.clamp(scale.pixels(60.), scale.pixels(MAX_AUTO_WIDTH))
}

/// In columns of the code font. A letter of Korean, Chinese or Japanese takes two.
fn text_length(value: &Value) -> usize {
    match value {
        Value::Null => 6,
        Value::Number(text) | Value::Text(text) | Value::Document(text) => {
            text.lines().next().unwrap_or("").chars().take(60).filter_map(UnicodeWidthChar::width).sum()
        }
        Value::Bytes(bytes) => (bytes.len() * 2 + 2).min(40),
    }
}
