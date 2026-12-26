//! Shows what came of a statement right below it. The text makes room for that with blank rows.

use std::{cell::RefCell, ops::Range, rc::Rc};

use gpui_kit::{
    AnyElement, App, Bounds, Context, Entity, Pixels, Rems, Window, canvas,
    component::input::{RangeDecoration, RangeDecorationCollection, RopeExt as _, Spacer, SpacerProvider},
    div, point,
    prelude::*,
    px, size, transparent_black,
};

use super::SqlEditor;
use crate::{
    statement_output::StatementOutput,
    theme::{dp, pixels},
};

/// Names a statement whose output is shown or on its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaceId(usize);

struct Place {
    id: PlaceId,
    /// Moves along when the text changes, and is empty once the statement is gone.
    statement: RangeDecorationCollection,
    output: Option<Entity<StatementOutput>>,
}

/// The blank rows, for the editor. It asks for them while it is drawn.
#[derive(Default)]
struct Room(RefCell<Vec<Spacer>>);

impl SpacerProvider for Room {
    fn spacers(&self, lines: Range<usize>, _: &App) -> Vec<Spacer> {
        self.0.borrow().iter().filter(|spacer| lines.contains(&spacer.line())).cloned().collect()
    }
}

#[derive(Default)]
pub struct Below {
    places: Vec<Place>,
    /// How many places there were so far.
    count: usize,
    room: Option<Rc<Room>>,
}

/// An output with its place among the rows of the editor.
struct Shown {
    output: Entity<StatementOutput>,
    line: usize,
    /// Blank rows below the same line that others have taken.
    taken: usize,
    rows: usize,
}

fn touches(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

impl SqlEditor {
    /// Remembers a statement that is about to run. What is below it already stays until there is
    /// something new.
    pub fn await_output(&mut self, statement: Range<usize>, cx: &mut Context<Self>) -> PlaceId {
        self.below.count += 1;
        let id = PlaceId(self.below.count);
        let mark = RangeDecoration::new(statement).with_color(transparent_black());
        let statement = self.state.update(cx, |state, cx| state.create_range_decorations_collection(vec![mark], cx));
        self.below.places.push(Place { id, statement, output: None });
        id
    }

    /// Shows the output below its statement, in the place of what was there. Says no if the user
    /// has deleted the statement in the meantime.
    pub fn show_below(&mut self, id: PlaceId, output: Entity<StatementOutput>, cx: &mut Context<Self>) -> bool {
        self.forget_deleted(cx);
        let place = |place: &Place| place.statement.get_ranges(cx).into_iter().next();
        let Some(statement) = self.below.places.iter().find(|other| other.id == id).and_then(place) else {
            return false;
        };
        self.drop_places(cx, |other, range| other.id != id && other.output.is_some() && touches(range, &statement));
        if let Some(place) = self.below.places.iter_mut().find(|place| place.id == id) {
            place.output = Some(output);
        }
        cx.notify();
        true
    }

    /// Everything that is shown below statements, or only below those that touch one of the ranges.
    pub fn outputs(&self, statements: Option<&[Range<usize>]>, cx: &App) -> Vec<Entity<StatementOutput>> {
        let is_wanted = |place: &&Place| {
            let ranges = place.statement.get_ranges(cx);
            statements.is_none_or(|wanted| wanted.iter().any(|wanted| ranges.iter().any(|r| touches(r, wanted))))
        };
        self.below.places.iter().filter(is_wanted).filter_map(|place| place.output.clone()).collect()
    }

    pub fn close_output(&mut self, output: &Entity<StatementOutput>, cx: &mut Context<Self>) {
        self.drop_places(cx, |place, _| place.output.as_ref() == Some(output));
    }

    pub fn close_outputs(&mut self, cx: &mut Context<Self>) {
        self.drop_places(cx, |_, _| true);
    }

    /// The run is over, so that nothing comes any more for the statements without an output.
    pub fn stop_waiting(&mut self, cx: &mut Context<Self>) {
        self.drop_places(cx, |place, _| place.output.is_none());
    }

    fn forget_deleted(&mut self, cx: &mut Context<Self>) {
        self.drop_places(cx, |_, statement| statement.is_empty());
    }

    fn drop_places(&mut self, cx: &mut Context<Self>, is_over: impl Fn(&Place, &Range<usize>) -> bool) {
        let mut over = Vec::new();
        self.below.places.retain(|place| {
            let statement = place.statement.get_ranges(cx).into_iter().next().unwrap_or_default();
            let is_over = is_over(place, &statement);
            if is_over {
                over.push(place.statement.clone());
            }
            !is_over
        });
        if !over.is_empty() {
            over.iter().for_each(|statement| statement.dispose(cx));
            cx.notify();
        }
    }

    /// Where each output goes, from the top.
    fn shown_below(&self, height: Pixels, cx: &App) -> Vec<Shown> {
        let text = self.state.read(cx).text();
        let ends = self.below.places.iter().filter_map(|place| {
            let output = place.output.clone()?;
            Some((place.statement.get_ranges(cx).first()?.end, output))
        });
        let mut ends: Vec<_> = ends.collect();
        ends.sort_by_key(|(end, _)| *end);
        let mut shown: Vec<Shown> = Vec::new();
        for (end, output) in ends {
            let line = text.offset_to_point(end).row;
            let before = shown.last().filter(|before| before.line == line);
            let taken = before.map_or(0, |before| before.taken + before.rows);
            let rows = ((output.read(cx).height(cx) + pixels(GAP, cx) * 2.) / height).ceil() as usize;
            shown.push(Shown { output, line, taken, rows });
        }
        shown
    }

    /// Draws the outputs over the rows that the text leaves free.
    pub(super) fn below(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.forget_deleted(cx);
        let height = self.state.read(cx).line_height()?;
        let shown = self.shown_below(height, cx);
        if shown.is_empty() && self.below.room.is_none() {
            return None;
        }
        self.make_room(&shown, cx);
        let state = self.state.clone();
        let outputs = shown.into_iter().map(|Shown { output, line, taken, rows }| {
            // The wheel still moves the text when the rows cannot move any further.
            let output = div().size_full().block_mouse_except_scroll().child(output).into_any_element();
            (line, taken, rows, output)
        });
        let outputs: Vec<_> = outputs.collect();
        // The rows of the text are only known once it has been laid out, which comes right before
        // this in the same frame.
        let place = move |area: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            let state = state.read(cx);
            let (Some(height), Some(left)) = (state.line_height(), state.text_origin_offset()) else {
                return Vec::new();
            };
            let (map, scrolled, gap) = (state.display_map(), state.scroll_offset().y, pixels(GAP, cx));
            // Without what the library leaves free around the text.
            let text = state.input_bounds();
            let placed = outputs.into_iter().filter_map(|(line, taken, rows, output)| {
                let top = height * (map.buffer_line_to_display_row_range(line)?.end + taken) as f32 + scrolled + gap;
                let room = size(text.size.width - left - gap * 2., height * rows as f32 - gap * 2.);
                let is_visible = top < area.size.height && top + room.height + gap > px(0.);
                is_visible.then_some((text.origin + point(left, top), room, output))
            });
            let mut placed: Vec<_> = placed.collect();
            for (origin, room, output) in &mut placed {
                output.prepaint_as_root(*origin, (*room).into(), window, cx);
            }
            placed.into_iter().map(|(_, _, output)| output).collect()
        };
        let paint = |_, outputs: Vec<AnyElement>, window: &mut Window, cx: &mut App| {
            outputs.into_iter().for_each(|mut output| output.paint(window, cx));
        };
        let layer = div().absolute().inset_0().overflow_hidden().child(canvas(place, paint).size_full());
        Some(layer.into_any_element())
    }

    fn make_room(&mut self, shown: &[Shown], cx: &mut Context<Self>) {
        let room = self.below.room.get_or_insert_with(|| {
            let room = Rc::new(Room::default());
            self.state.update(cx, |state, cx| state.set_spacer_provider(Some(room.clone()), cx));
            room
        });
        let mut spacers: Vec<Spacer> = Vec::new();
        for Shown { line, taken, rows, .. } in shown {
            if *taken > 0 {
                spacers.pop();
            }
            spacers.push(Spacer::below(*line, taken + rows));
        }
        if *room.0.borrow() != spacers {
            room.0.replace(spacers);
            self.state.update(cx, |state, cx| state.refresh_spacers(cx));
        }
    }
}

/// Around an output.
const GAP: Rems = dp(4.);
