//! Asks which schemas of a database the explorer shows.

use std::{collections::BTreeSet, rc::Rc};

use gpui_kit::{
    App, Context, SharedString, Window,
    component::{WindowExt as _, button::Button, checkbox::Checkbox, h_flex, v_flex},
    prelude::*,
};

use crate::{
    language::tr,
    theme::{TEXT, dp},
    widgets::{dialog_button, dialog_footer, plain},
};

pub struct SchemaDialog {
    schemas: Vec<SharedString>,
    hidden: BTreeSet<String>,
}

impl SchemaDialog {
    /// `on_chosen` gets the names of the schemas to hide.
    pub fn open(
        database: String,
        schemas: Vec<SharedString>,
        hidden: BTreeSet<String>,
        on_chosen: impl Fn(BTreeSet<String>, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let dialog = cx.new(|_| Self { schemas, hidden });
        let confirm = {
            let dialog = dialog.clone();
            Rc::new(move |cx: &mut App| on_chosen(dialog.read(cx).hidden.clone(), cx))
        };
        window.open_dialog(cx, move |view, _, cx| {
            let (enter, click) = (confirm.clone(), confirm.clone());
            plain(view, dp(380.), cx)
                .title(tr!("Schemas of {name}", name = database))
                .child(dialog.clone())
                .on_ok(move |_, _, cx| {
                    enter(cx);
                    true
                })
                .footer(dialog_footer(tr!("OK"), true, move |window, cx| {
                    window.close_dialog(cx);
                    click(cx);
                }))
        });
    }

    fn show(&mut self, index: usize, show: bool) {
        let name = self.schemas[index].to_string();
        if show {
            self.hidden.remove(&name);
        } else {
            self.hidden.insert(name);
        }
    }
}

impl Render for SchemaDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let every = |id: &'static str, label: &'static str, show: bool| {
            let dialog = cx.entity();
            dialog_button(Button::new(id).label(label), move |_, cx| {
                dialog.update(cx, |dialog, cx| {
                    (0..dialog.schemas.len()).for_each(|index| dialog.show(index, show));
                    cx.notify();
                });
            })
        };
        let buttons = h_flex().gap(dp(8.)).child(every("all", tr!("Show All"), true)).child(every(
            "none",
            tr!("Hide All"),
            false,
        ));
        let rows = self.schemas.iter().enumerate().map(|(index, name)| {
            let toggle = cx.listener(move |dialog, show: &bool, _, cx| {
                dialog.show(index, *show);
                cx.notify();
            });
            Checkbox::new(("schema", index))
                .label(name.clone())
                .checked(!self.hidden.contains(name.as_ref()))
                .on_change(toggle)
        });
        let rows = v_flex().id("schemas").max_h(dp(360.)).overflow_y_scroll().p(dp(3.)).gap(dp(8.)).children(rows);
        // The first control gets the focus. Enter on a checkbox means OK, but on one of
        // the buttons it would undo the choice.
        v_flex().text_size(TEXT).gap(dp(12.)).child(rows).child(buttons)
    }
}
