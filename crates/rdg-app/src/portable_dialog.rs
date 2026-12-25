//! Asks which settings go into a file, or come out of one.

use std::{collections::BTreeSet, rc::Rc};

use gpui_kit::{
    App, Context, SharedString, Window,
    component::{WindowExt as _, checkbox::Checkbox, v_flex},
    div,
    prelude::*,
};
use rdg_db::portable::{Part, Portable};

use crate::{
    language::tr,
    theme::{SMALL_TEXT, dp, palette},
    widgets::{dialog_footer, plain},
};

pub struct PortableDialog {
    /// With what there is of each.
    parts: Vec<(Part, usize)>,
    chosen: BTreeSet<Part>,
    note: &'static str,
}

impl PortableDialog {
    pub fn open(
        title: impl Into<SharedString>,
        button: &'static str,
        note: &'static str,
        portable: &Portable,
        on_ok: impl Fn(&BTreeSet<Part>, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let parts: Vec<_> = Part::ALL.into_iter().map(|part| (part, portable.count(part))).collect();
        let parts: Vec<_> = parts.into_iter().filter(|(_, count)| *count > 0).collect();
        let chosen = parts.iter().map(|(part, _)| *part).collect();
        let (form, title, on_ok) = (cx.new(|_| Self { parts, chosen, note }), title.into(), Rc::new(on_ok));
        window.open_dialog(cx, move |dialog, _, cx| {
            let any = !form.read(cx).chosen.is_empty();
            let (form, on_ok) = (form.clone(), on_ok.clone());
            plain(dialog, dp(440.), cx).title(title.clone()).child(form.clone()).footer(dialog_footer(
                button,
                any,
                move |window, cx| {
                    let chosen = form.read(cx).chosen.clone();
                    window.close_dialog(cx);
                    on_ok(&chosen, window, cx);
                },
            ))
        });
    }
}

impl Render for PortableDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let checks = self.parts.iter().enumerate().map(|(index, &(part, count))| {
            let label = match part {
                Part::Settings => tr!("Settings, colors and shortcuts").to_owned(),
                Part::Templates => tr!("Statement templates ({count})", count),
                Part::Sources => tr!("Data sources ({count})", count),
                Part::Consoles => tr!("Query consoles ({count})", count),
            };
            let check = Checkbox::new(index).label(label).checked(self.chosen.contains(&part));
            check.on_change(cx.listener(move |form, on: &bool, _, cx| {
                if *on {
                    form.chosen.insert(part)
                } else {
                    form.chosen.remove(&part)
                };
                cx.notify();
            }))
        });
        let note = div().text_size(SMALL_TEXT).text_color(palette(cx).text_muted).child(self.note);
        v_flex().gap(dp(10.)).children(checks).child(note)
    }
}
