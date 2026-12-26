//! Shows where a debugged routine stops, and where it is now.

use std::{collections::BTreeSet, ops::Range, rc::Rc};

use gpui_kit::{
    App, Context, Pixels, Point,
    assets::IconName,
    component::input::{
        InputHitArea, LineDecoration, LineDecorationCollection, LineDecorationProvider, RangeDecoration,
        RangeDecorationCollection, RangeDecorationStyle,
    },
};

use super::SqlEditor;
use crate::theme::palette;

/// All lines count from 0.
#[derive(Debug, Clone, Default)]
pub struct Places {
    pub breakpoints: BTreeSet<usize>,
    pub current: Option<usize>,
}

impl LineDecorationProvider for Places {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let colors = palette(cx);
        let (stop, here) = ((IconName::CircleDot, colors.danger), (IconName::ArrowRight, colors.warning));
        let icon = |row| match (self.breakpoints.contains(&row), self.current == Some(row)) {
            (true, _) => Some(stop),
            (false, true) => Some(here),
            (false, false) => None,
        };
        let marked = rows.filter_map(|row| Some((row, icon(row)?)));
        marked.map(|(row, (icon, color))| LineDecoration::new(row).with_gutter_icon(icon.path(), color)).collect()
    }

    fn has_gutter_icons(&self) -> bool {
        true
    }
}

/// What the editor draws of the [`Places`].
pub(super) struct Marks {
    icons: LineDecorationCollection,
    /// The caret is in the current line too. Its colour would hide one of the whole line.
    current: RangeDecorationCollection,
}

impl SqlEditor {
    pub fn show_places(&mut self, places: Places, cx: &mut Context<Self>) {
        let line = places.current.map(|line| self.line_range(line, cx));
        if let Some(line) = &line {
            self.go_to(line.start..line.start, cx);
        }
        let places = Rc::new(places);
        let marks = self.places.get_or_insert_with(|| {
            self.state.update(cx, |state, cx| Marks {
                icons: state.create_line_decorations_collection(places.clone(), cx),
                current: state.create_range_decorations_collection(Vec::new(), cx),
            })
        });
        marks.icons.set_provider(places, cx);
        let fill = |line| RangeDecoration::new(line).with_style(RangeDecorationStyle::Fill);
        let color = palette(cx).found();
        marks.current.set(line.map(|line| fill(line).with_color(color)).into_iter().collect(), cx);
    }

    /// The line whose number is at this point.
    pub fn line_beside(&self, position: Point<Pixels>, cx: &App) -> Option<usize> {
        let hit = self.state.read(cx).hit_test(position)?;
        hit.row.filter(|_| matches!(hit.area, InputHitArea::Gutter { .. }))
    }
}
