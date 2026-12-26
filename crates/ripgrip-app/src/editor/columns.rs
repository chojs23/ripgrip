//! Selects a block: the same columns in several lines.
//!
//! The library does this for a drag with Alt and Shift. While the mode is on, every drag does it,
//! and so do the arrows with Shift.

use std::ops::Range;

use gpui_kit::{
    Context, HitboxBehavior, IntoElement, Modifiers, MouseButton, MouseDownEvent, PlatformInput, Window, canvas,
    component::input::InputHitArea, prelude::*,
};

use super::{SqlEditor, ToggleColumns};

/// Moves the corner of the block that is not fixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = sql_editor, no_json)]
pub enum SelectColumns {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Default)]
pub struct Columns {
    pub are_on: bool,
    block: Option<Block>,
}

/// Lines and columns count from 0, and columns in characters.
#[derive(Clone, Copy, Default)]
struct Corner {
    line: usize,
    column: usize,
}

struct Block {
    fixed: Corner,
    moving: Corner,
    /// What is selected because of it, to see whether the user has selected something else.
    selected: Vec<Range<usize>>,
}

impl Corner {
    fn of(text: &str, offset: usize) -> Self {
        let start = text[..offset].rfind('\n').map_or(0, |end| end + 1);
        Self { line: text[..start].matches('\n').count(), column: text[start..offset].chars().count() }
    }
}

/// The part of each line that is in the block. The line of the moving corner comes first. Lines that
/// end before the block are left out.
fn parts(text: &str, fixed: Corner, moving: Corner) -> Vec<Range<usize>> {
    let (first, last) = (fixed.line.min(moving.line), fixed.line.max(moving.line));
    let (left, right) = (fixed.column.min(moving.column), fixed.column.max(moving.column));
    let mut start = 0;
    let mut parts = Vec::new();
    for (number, line) in text.split('\n').enumerate().take(last + 1) {
        let offset = |column| line.char_indices().map(|(offset, _)| offset).chain([line.len()]).nth(column);
        if number >= first
            && let Some(left) = offset(left)
        {
            parts.push((number, start + left..start + offset(right).unwrap_or(line.len())));
        }
        start += line.len() + 1;
    }
    parts.sort_by_key(|(number, _)| number.abs_diff(moving.line));
    parts.into_iter().map(|(_, part)| part).collect()
}

impl SqlEditor {
    pub(super) fn toggle_columns(&mut self, _: &ToggleColumns, _: &mut Window, cx: &mut Context<Self>) {
        self.columns = Columns { are_on: !self.columns.are_on, block: None };
        cx.notify();
    }

    pub fn selects_columns(&self) -> bool {
        self.columns.are_on
    }

    pub(super) fn select_columns(&mut self, step: &SelectColumns, _: &mut Window, cx: &mut Context<Self>) {
        let text = self.text(cx);
        let state = self.state.read(cx);
        let mut selected: Vec<_> = state.selections().into_iter().map(|(range, _)| range).collect();
        selected.sort_by_key(|range| range.start);
        let block = self.columns.block.take().filter(|block| block.selected == selected);
        let (fixed, mut moving) = match block {
            Some(block) => (block.fixed, block.moving),
            None => {
                let (caret, selection) = (state.cursor(), state.selected_range());
                let other = if caret == selection.start { selection.end } else { selection.start };
                (Corner::of(&text, other), Corner::of(&text, caret))
            }
        };
        let last = text.matches('\n').count();
        match step {
            SelectColumns::Up => moving.line = moving.line.saturating_sub(1),
            SelectColumns::Down => moving.line = (moving.line + 1).min(last),
            SelectColumns::Left => moving.column = moving.column.saturating_sub(1),
            SelectColumns::Right => {
                let lines = fixed.line.min(moving.line)..=fixed.line.max(moving.line);
                let widths = text.split('\n').enumerate().filter(|(number, _)| lines.contains(number));
                let widest = widths.map(|(_, line)| line.chars().count()).max().unwrap_or(0);
                moving.column = (moving.column + 1).min(widest);
            }
        }
        let is_reversed = moving.column < fixed.column;
        let mut selected = parts(&text, fixed, moving);
        let selections = selected.iter().map(|part| (part.clone(), is_reversed)).collect();
        self.state.update(cx, |state, cx| state.set_selections(selections, cx));
        selected.sort_by_key(|range| range.start);
        self.columns.block = Some(Block { fixed, moving, selected });
    }

    /// Lies over the text, and tells the library that Alt and Shift are down.
    pub(super) fn column_drag(&self) -> impl IntoElement + use<> {
        let state = self.state.clone();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, area, window, _| {
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    let is_plain = event.modifiers == Modifiers::default() && event.click_count == 1;
                    // A list over the text is not part of it.
                    let is_here = phase.capture() && area.is_hovered(window);
                    if !is_here || event.button != MouseButton::Left || !is_plain {
                        return;
                    }
                    let hit = state.read(cx).hit_test(event.position);
                    if hit.is_some_and(|hit| matches!(hit.area, InputHitArea::Text { .. })) {
                        cx.stop_propagation();
                        let modifiers = Modifiers { alt: true, shift: true, ..Default::default() };
                        let press = MouseDownEvent { modifiers, ..event.clone() };
                        window.defer(cx, move |window, cx| {
                            window.dispatch_event(PlatformInput::MouseDown(press), cx);
                        });
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
}
