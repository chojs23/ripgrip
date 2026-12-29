//! Draws a frame around the whole statement at the caret, and one around the query in it that can run alone.
//!
//! The library can frame a range too, but it follows the end of each line, and it cuts off what
//! lies left of the first letter, which is where the left side has to be.

use std::ops::Range;

use gpui_kit::{
    Bounds, ContentMask, Context, Hsla, IntoElement, Pixels, Point, Window, canvas,
    component::input::{EditorState, RopeExt as _},
    fill, point,
    prelude::*,
    px,
};

use super::SqlEditor;
use crate::theme::palette;

/// The part of the editor that shows text, without the line numbers.
pub(super) fn text_area(state: &EditorState, area: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let left = state.input_bounds().left() + state.text_origin_offset()?;
    Some(Bounds::from_corners(point(left, area.top()), area.bottom_right()))
}

/// The lines in view, from the top. Lines in a fold are left out.
pub(super) fn lines_in_view(state: &EditorState, area: Bounds<Pixels>) -> Vec<usize> {
    let Some(height) = state.line_height() else { return Vec::new() };
    let map = state.display_map();
    let first = (-state.scroll_offset().y / height).max(0.) as usize;
    let end = (first + (area.size.height / height) as usize + 2).min(map.display_row_count());
    let mut lines: Vec<usize> = (first..end).map(|row| map.display_row_to_buffer_line(row)).collect();
    lines.dedup();
    lines
}

/// Where the letters of a statement are.
struct Outline {
    /// Of its first line and its last one, unless they are out of view.
    first: Option<Bounds<Pixels>>,
    last: Option<Bounds<Pixels>>,
    /// The widest of its lines in view.
    left: Pixels,
    right: Pixels,
}

impl Outline {
    fn of(statement: &Range<usize>, state: &EditorState, area: Bounds<Pixels>) -> Option<Self> {
        let (text, height) = (state.text(), state.line_height()?);
        let (top, bottom) = (text.offset_to_point(statement.start).row, text.offset_to_point(statement.end).row);
        let mut outline: Option<Self> = None;
        for line in lines_in_view(state, area).into_iter().filter(|line| (top..=bottom).contains(line)) {
            let (start, end) = (text.line_start_offset(line), text.line_end_offset(line));
            let blank = text.slice(start..end).chars().take_while(|letter| letter.is_whitespace());
            let start = start + blank.map(char::len_utf8).sum::<usize>();
            let letters = start.max(statement.start)..end.min(statement.end);
            let Some(mut place) = state.range_to_bounds(&letters).filter(|_| !letters.is_empty()) else { continue };
            // A line that goes on in the next row fills the first one.
            if place.size.height > height * 1.5 {
                let left = place.left().min(area.left() + state.scroll_offset().x);
                place = Bounds::from_corners(point(left, place.top()), point(area.right() - px(2.), place.bottom()));
            }
            // The left side is beside the first letters.
            place = Bounds::from_corners(place.origin - point(px(1.), px(0.)), place.bottom_right());
            let outline =
                outline.get_or_insert(Self { first: None, last: None, left: place.left(), right: place.right() });
            outline.left = outline.left.min(place.left());
            outline.right = outline.right.max(place.right());
            if line == top {
                outline.first = Some(place);
            }
            if line == bottom {
                outline.last = Some(place);
            }
        }
        outline
    }

    /// The sides of the frame. Only the first line and the last one are shorter than the rest.
    fn sides(&self, area: Bounds<Pixels>) -> Vec<(Point<Pixels>, Point<Pixels>)> {
        // What goes on out of view has no end there.
        let beyond = px(4.);
        let top = self.first.map_or(area.top() - beyond, |first| first.top());
        let bottom = self.last.map_or(area.bottom() + beyond, |last| last.bottom());
        let is_one_line = self.first.is_some() && self.first == self.last;
        let (from, below_first) = match self.first {
            Some(first) if !is_one_line => (first.left(), first.bottom()),
            _ => (self.left, top),
        };
        let (to, above_last) = match self.last {
            Some(last) if !is_one_line => (last.right(), last.top()),
            _ => (self.right, bottom),
        };
        vec![
            (point(from, top), point(self.right, top)),
            (point(self.right, top), point(self.right, above_last)),
            (point(to, above_last), point(self.right, above_last)),
            (point(to, above_last), point(to, bottom)),
            (point(self.left, bottom), point(to, bottom)),
            (point(self.left, below_first), point(self.left, bottom)),
            (point(self.left, below_first), point(from, below_first)),
            (point(from, top), point(from, below_first)),
        ]
    }
}

/// Paints a line of one pixel. On the edge between two pixels it would be blurred.
fn paint_side((from, to): (Point<Pixels>, Point<Pixels>), color: Hsla, window: &mut Window) {
    let scale = window.scale_factor();
    let snap = |place: Pixels| px((place.as_f32() * scale).round() / scale);
    let (from, to, width) = (from.map(snap), to.map(snap), px(scale.round().max(1.) / scale));
    // A side that has no length belongs to a corner that is not there.
    if from != to {
        window.paint_quad(fill(Bounds::from_corners(from, to + point(width, width)), color));
    }
}

impl SqlEditor {
    pub(super) fn frame(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let framed = self.framed.clone();
        if framed.is_empty() {
            return None;
        }
        let (state, color) = (self.state.clone(), palette(cx).success);
        let paint = move |area, (), window: &mut Window, cx: &mut gpui_kit::App| {
            let state = state.read(cx);
            let Some(text) = text_area(state, area) else { return };
            let shown = Bounds::from_corners(text.origin - point(px(1.), px(0.)), text.bottom_right());
            window.with_content_mask(Some(ContentMask { bounds: shown }), |window| {
                for (index, place) in framed.iter().enumerate() {
                    // The innermost one is what the user looks at.
                    let color = color.opacity(if index + 1 == framed.len() { 0.7 } else { 0.35 });
                    let sides = Outline::of(place, state, text).map(|outline| outline.sides(text));
                    sides.into_iter().flatten().for_each(|side| paint_side(side, color, window));
                }
            });
        };
        Some(canvas(|_, _, _| (), paint).absolute().inset_0())
    }
}
