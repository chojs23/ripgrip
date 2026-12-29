//! Shows what became of the statements that ran: a mark beside the line number, and the time that
//! it took behind the statement. Both belong to the statement as it was, so they go with an edit.

use std::{cell::RefCell, ops::Range, rc::Rc, time::Duration};

use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Context, Entity, Hsla, Pixels, Point, Rems, Role,
    SharedString, Window,
    assets::IconName,
    base::TestSupportExt as _,
    canvas,
    component::input::{
        EditorState, GutterColumn, LineDecoration, LineDecorationProvider, RangeDecoration, RangeDecorationCollection,
        Rope, RopeExt as _,
    },
    div, point,
    prelude::*,
    transparent_black,
};
use ripgrip_db::Engine;

use super::{
    SqlEditor,
    frame::{lines_in_view, text_area},
};
use crate::{
    language::tr,
    tasks::time_taken,
    theme::{dp, palette, pixels},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Others run before it.
    Waiting,
    Running,
    Done(Duration),
    Failed(Duration),
}

impl Outcome {
    fn is_over(self) -> bool {
        matches!(self, Self::Done(_) | Self::Failed(_))
    }
}

#[derive(Clone)]
struct Ran {
    /// Its place in the run that goes on.
    index: Option<usize>,
    text: String,
    around: Around,
    /// Moves along when the text around it changes.
    place: RangeDecorationCollection,
    /// Of its first line and its last one.
    rows: (usize, usize),
    outcome: Outcome,
}

/// The first letters before and after a statement that are not blank. What is written right at one
/// of its ends lies outside of its place, but belongs to it.
#[derive(Clone, Copy)]
struct Around {
    before: Option<u8>,
    after: Option<u8>,
}

impl Around {
    fn of(place: &Range<usize>, text: &Rope, engine: Engine) -> Self {
        // In these, a statement ends with its line.
        let ends_with_line = matches!(engine, Engine::Redis | Engine::MongoDb);
        let before =
            (0..place.start).rev().map(|at| text.byte(at)).find(|byte| *byte == b'\n' || !byte.is_ascii_whitespace());
        let is_end = |byte: &u8| ends_with_line && *byte == b'\n' || !byte.is_ascii_whitespace();
        let after = (place.end..text.len()).map(|at| text.byte(at)).find(is_end);
        Self { before: before.filter(|byte| *byte != b'\n'), after: after.filter(|byte| *byte != b'\n') }
    }

    /// Whether the statement still begins and ends where it did.
    fn is_like(self, old: Self) -> bool {
        let same = |new: Option<u8>, old| new.is_none_or(|byte| byte == b';') || new == old;
        same(self.before, old.before) && same(self.after, old.after)
    }
}

/// All statements with a mark, from the top.
#[derive(Clone, Default)]
pub(super) struct RanStatements(Rc<RefCell<Vec<Ran>>>);

impl LineDecorationProvider for RanStatements {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let (all, colors) = (self.0.borrow(), palette(cx));
        let first = all.partition_point(|ran| ran.rows.0 < rows.start);
        let mut marks: Vec<(usize, IconName, Hsla)> = Vec::new();
        for ran in all[first..].iter().take_while(|ran| ran.rows.0 < rows.end) {
            let (icon, color) = match ran.outcome {
                Outcome::Waiting => continue,
                Outcome::Running => (IconName::LoaderCircle, colors.text_muted),
                Outcome::Done(_) => (IconName::Check, colors.success),
                Outcome::Failed(_) => (IconName::CircleAlert, colors.danger),
            };
            match marks.last_mut().filter(|(row, ..)| *row == ran.rows.0) {
                // A line has room for one, and a failure must not hide behind the next statement.
                Some((_, IconName::CircleAlert, _)) => {}
                Some(mark) => *mark = (ran.rows.0, icon, color),
                None => marks.push((ran.rows.0, icon, color)),
            }
        }
        marks
            .into_iter()
            .map(|(row, icon, color)| LineDecoration::new(row).with_gutter_icon(icon.path(), color))
            .collect()
    }

    fn has_gutter_icons(&self) -> bool {
        true
    }
}

fn rows(state: &EditorState, place: &Range<usize>) -> (usize, usize) {
    let row = |at| state.text().offset_to_point(at).row;
    (row(place.start), row(place.end))
}

impl SqlEditor {
    /// Leaves room for the marks from the start, so that the text does not move with the first one.
    pub fn show_outcomes(&mut self, cx: &mut Context<Self>) {
        let ran = Rc::new(self.ran.clone());
        self.state.update(cx, |state, cx| {
            // The marks belong between the numbers and the text.
            state.set_gutter_order([GutterColumn::FoldIcons, GutterColumn::Icons, GutterColumn::LineNumbers], cx);
            state.create_line_decorations_collection(ran, cx);
        });
    }

    /// These statements are about to run, one after the other.
    pub fn await_outcomes(&mut self, statements: &[Range<usize>], cx: &mut Context<Self>) {
        self.drop_ran(cx, |place| statements.iter().any(|new| place.start < new.end && new.start < place.end));
        let engine = self.language.engine.get();
        let new = self.state.update(cx, |state, cx| {
            let new = statements.iter().enumerate().map(|(index, statement)| {
                let mark = RangeDecoration::new(statement.clone()).with_color(transparent_black());
                Ran {
                    index: Some(index),
                    text: state.text().slice(statement.clone()).to_string(),
                    around: Around::of(statement, state.text(), engine),
                    place: state.create_range_decorations_collection(vec![mark], cx),
                    rows: rows(state, statement),
                    outcome: if index == 0 { Outcome::Running } else { Outcome::Waiting },
                }
            });
            new.collect::<Vec<_>>()
        });
        let mut all = self.ran.0.borrow_mut();
        all.extend(new);
        all.sort_by_cached_key(|ran| ran.place.get_ranges(cx).first().map(|place| place.start));
        drop(all);
        cx.notify();
    }

    pub fn show_outcome(&mut self, index: usize, outcome: Outcome, cx: &mut Context<Self>) {
        for ran in self.ran.0.borrow_mut().iter_mut() {
            if ran.index == Some(index) {
                ran.outcome = outcome;
            } else if ran.index == Some(index + 1) {
                ran.outcome = Outcome::Running;
            }
        }
        cx.notify();
    }

    /// The run is over. What has not come to an end until now never does.
    pub fn end_outcomes(&mut self, cx: &mut Context<Self>) {
        self.ran.0.borrow_mut().retain_mut(|ran| {
            ran.index = None;
            if !ran.outcome.is_over() {
                ran.place.dispose(cx);
            }
            ran.outcome.is_over()
        });
        cx.notify();
    }

    /// Shows the same as another editor with the same text.
    pub(super) fn copy_outcomes(&mut self, other: &RanStatements, cx: &mut Context<Self>) {
        let all = other.0.borrow();
        let all = all.iter().filter_map(|ran| {
            let place = ran.place.get_ranges(cx).into_iter().next()?;
            Some((ran.clone(), place))
        });
        let all: Vec<_> = all.collect();
        let copies = self.state.update(cx, |state, cx| {
            let copies = all.into_iter().map(|(ran, place)| {
                let mark = RangeDecoration::new(place).with_color(transparent_black());
                Ran { place: state.create_range_decorations_collection(vec![mark], cx), ..ran }
            });
            copies.collect()
        });
        self.ran.0.replace(copies);
    }

    pub(super) fn forget_outcomes(&mut self, cx: &mut Context<Self>) {
        self.drop_ran(cx, |_| true);
    }

    fn drop_ran(&mut self, cx: &mut Context<Self>, is_over: impl Fn(&Range<usize>) -> bool) {
        self.ran.0.borrow_mut().retain(|ran| {
            let is_over = ran.place.get_ranges(cx).first().is_none_or(&is_over);
            if is_over {
                ran.place.dispose(cx);
            }
            !is_over
        });
    }

    /// The text has changed.
    pub(super) fn follow_outcomes(&mut self, cx: &mut Context<Self>) {
        let (state, engine) = (self.state.clone(), self.language.engine.get());
        self.ran.0.borrow_mut().retain_mut(|ran| {
            let place = ran.place.get_ranges(cx).into_iter().next();
            let same = place.filter(|place| {
                let text = state.read(cx).text();
                let around = Around::of(place, text, engine);
                around.is_like(ran.around) && text.slice(place.clone()) == ran.text.as_str()
            });
            match &same {
                Some(place) => ran.rows = rows(state.read(cx), place),
                None => ran.place.dispose(cx),
            }
            same.is_some()
        });
    }

    /// The times, each behind the line that its statement ends in.
    pub(super) fn times(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.ran.0.borrow().is_empty() {
            return None;
        }
        let (state, ran, color) = (self.state.clone(), self.ran.clone(), palette(cx).text_faint);
        let place = move |area: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            let shown = text_area(state.read(cx), area).map(|bounds| ContentMask { bounds });
            let mut times = times(&ran, &state, area, color, cx);
            window.with_content_mask(shown, |window| {
                for (time, origin) in &mut times {
                    time.prepaint_as_root(*origin, AvailableSpace::min_size(), window, cx);
                }
            });
            (shown, times)
        };
        let paint = |_, (shown, times): (_, Vec<(AnyElement, _)>), window: &mut Window, cx: &mut App| {
            window.with_content_mask(shown, |window| {
                times.into_iter().for_each(|(mut time, _)| time.paint(window, cx));
            });
        };
        Some(div().absolute().inset_0().child(canvas(place, paint).size_full()))
    }
}

/// The time of each statement that ends in view, and where it goes.
fn times(
    ran: &RanStatements,
    state: &Entity<EditorState>,
    area: Bounds<Pixels>,
    color: Hsla,
    cx: &App,
) -> Vec<(AnyElement, Point<Pixels>)> {
    let (state, all) = (state.read(cx), ran.0.borrow());
    let Some(height) = state.line_height() else { return Vec::new() };
    let times = lines_in_view(state, area).into_iter().filter_map(|line| {
        // Behind a line with more than one statement is room for the last one.
        let after = all.partition_point(|ran| ran.rows.1 <= line);
        let ran = all[..after].last().filter(|ran| ran.rows.1 == line)?;
        let (name, time) = match ran.outcome {
            Outcome::Done(time) => (tr!("Completed"), time),
            Outcome::Failed(time) => (tr!("Failed"), time),
            Outcome::Waiting | Outcome::Running => return None,
        };
        let end = state.text().line_end_offset(line);
        let time = SharedString::from(time_taken(time));
        let element = div()
            .id(("time", line))
            .role(Role::Label)
            .aria_label(name)
            .aria_value(time.clone())
            .test_support()
            .h(height)
            .line_height(height)
            .whitespace_nowrap()
            .text_color(color)
            .child(time);
        let end = state.range_to_bounds(&(end..end))?;
        Some((element.into_any_element(), point(end.right() + pixels(GAP, cx), end.top())))
    });
    times.collect()
}

/// Between a statement and its time.
const GAP: Rems = dp(16.);
