//! A list of databases that were found somewhere, with a tick for each that the user wants to add.

use std::collections::BTreeSet;

use gpui_kit::{
    Context,
    component::{Disableable as _, checkbox::Checkbox, h_flex, v_flex},
    div,
    prelude::*,
};

use crate::{
    language::tr,
    theme::{dp, palette},
    widgets::small_text,
};

pub struct Line {
    pub name: String,
    /// There is such a data source, so nobody can add another one by mistake.
    pub is_known: bool,
    /// What else there is to say, each with the width of its column.
    pub about: Vec<(f32, String)>,
    /// Takes the rest of the line.
    pub place: String,
}

/// The positions of the lines with a tick.
#[derive(Default)]
pub struct Ticks(BTreeSet<usize>);

/// Where the dialog has its ticks.
pub type Of<D> = fn(&mut D) -> &mut Ticks;

impl Ticks {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn add(&mut self, index: usize) {
        self.0.insert(index);
    }

    pub fn of<'a, T>(&'a self, all: &'a [T]) -> impl Iterator<Item = &'a T> {
        self.0.iter().filter_map(|index| all.get(*index))
    }

    pub fn list<D: 'static>(&self, lines: Vec<Line>, of: Of<D>, cx: &mut Context<D>) -> impl IntoElement + use<D> {
        let muted = palette(cx).text_muted;
        let rows = lines.into_iter().enumerate().map(|(index, line)| {
            let tick = Checkbox::new(("found", index))
                .label(line.name)
                .checked(self.0.contains(&index))
                .disabled(line.is_known)
                .on_change(cx.listener(move |dialog, on: &bool, _, cx| {
                    match *on {
                        true => of(dialog).0.insert(index),
                        false => of(dialog).0.remove(&index),
                    };
                    cx.notify();
                }));
            let about =
                line.about.into_iter().map(|(width, text)| small_text(text, muted).truncate().w(dp(width)).flex_none());
            let place = if line.is_known { tr!("Already here").to_owned() } else { line.place };
            h_flex()
                .h(dp(26.))
                .flex_none()
                .gap(dp(12.))
                .child(div().w(dp(210.)).flex_none().min_w_0().overflow_hidden().child(tick))
                .children(about)
                .child(small_text(place, muted).truncate().flex_1().min_w_0())
        });
        v_flex().id("found").max_h(dp(300.)).overflow_y_scroll().children(rows.collect::<Vec<_>>())
    }

    /// Takes all that are not here yet, or none.
    pub fn all<D: 'static>(
        &self,
        label: String,
        lines: &[Line],
        of: Of<D>,
        cx: &mut Context<D>,
    ) -> impl IntoElement + use<D> {
        let new = lines.iter().enumerate().filter(|(_, line)| !line.is_known);
        let new: BTreeSet<_> = new.map(|(index, _)| index).collect();
        Checkbox::new("all").label(label).checked(!new.is_empty() && self.0 == new).disabled(new.is_empty()).on_change(
            cx.listener(move |dialog, on: &bool, _, cx| {
                of(dialog).0 = if *on { new.clone() } else { BTreeSet::new() };
                cx.notify();
            }),
        )
    }
}
