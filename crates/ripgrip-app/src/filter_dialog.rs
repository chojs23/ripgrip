//! Asks which values of a column the grid shows.

use std::{collections::HashSet, ops::Range, rc::Rc};

use gpui_kit::{
    AnyElement, App, Context, Entity, SharedString, Subscription, Window,
    component::{
        WindowExt as _,
        button::Button,
        checkbox::Checkbox,
        h_flex,
        input::{InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::*,
    uniform_list,
};
use ripgrip_db::Value;

use crate::{
    language::tr,
    theme::{TEXT, code_font, dp, palette},
    widgets::{dialog_button, dialog_footer, plain, small_text, text_field},
};

/// A value of the column, as the grid shows it, and how many rows have it.
pub struct Choice {
    pub value: Value,
    pub text: SharedString,
    pub count: usize,
}

pub struct FilterDialog {
    choices: Vec<Choice>,
    /// By their position in `choices`.
    hidden: HashSet<usize>,
    search: Entity<InputState>,
    /// The positions of those that the search finds.
    found: Vec<usize>,
    _searched: Subscription,
}

impl FilterDialog {
    /// `shown` is what the grid shows now, or `None` for all. `on_chosen` gets the same.
    pub fn open(
        column: &str,
        choices: Vec<Choice>,
        shown: Option<&HashSet<Value>>,
        on_chosen: impl Fn(Option<HashSet<Value>>, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let is_hidden = |(_, choice): &(usize, &Choice)| shown.is_some_and(|shown| !shown.contains(&choice.value));
        let hidden = choices.iter().enumerate().filter(is_hidden).map(|(index, _)| index).collect();
        let dialog = cx.new(|cx| {
            let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("Search")));
            let searched = cx.subscribe(&search, |dialog: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    dialog.search(cx);
                }
            });
            let found = (0..choices.len()).collect();
            Self { choices, hidden, search, found, _searched: searched }
        });
        let search = dialog.read(cx).search.clone();
        window.defer(cx, move |window, cx| search.update(cx, |search, cx| search.focus(window, cx)));
        let confirm = {
            let dialog = dialog.clone();
            Rc::new(move |window: &mut Window, cx: &mut App| on_chosen(dialog.read(cx).chosen(), window, cx))
        };
        let title = tr!("Filter {column}", column);
        window.open_dialog(cx, move |view, _, cx| {
            let (enter, click) = (confirm.clone(), confirm.clone());
            plain(view, dp(420.), cx)
                .title(title.clone())
                .child(dialog.clone())
                .on_ok(move |_, window, cx| {
                    enter(window, cx);
                    true
                })
                .footer(dialog_footer(tr!("OK"), true, move |window, cx| {
                    window.close_dialog(cx);
                    click(window, cx);
                }))
        });
    }

    /// Whoever searches for something wants to see that and nothing else.
    fn chosen(&self) -> Option<HashSet<Value>> {
        let chosen = self.found.iter().filter(|index| !self.hidden.contains(index));
        let chosen: HashSet<_> = chosen.map(|index| self.choices[*index].value.clone()).collect();
        (chosen.len() < self.choices.len()).then_some(chosen)
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let wanted = self.search.read(cx).value().to_lowercase();
        let is_found = |index: &usize| self.choices[*index].text.to_lowercase().contains(&wanted);
        self.found = (0..self.choices.len()).filter(is_found).collect();
        cx.notify();
    }

    fn show(&mut self, index: usize, show: bool) {
        if show {
            self.hidden.remove(&index);
        } else {
            self.hidden.insert(index);
        }
    }

    fn rows(&mut self, positions: Range<usize>, _: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let colors = palette(cx);
        let row = |index: &usize| {
            let (index, choice) = (*index, &self.choices[*index]);
            let toggle = cx.listener(move |dialog, show: &bool, _, cx| {
                dialog.show(index, *show);
                cx.notify();
            });
            let checkbox = Checkbox::new(("value", index))
                .label(choice.text.clone())
                .checked(!self.hidden.contains(&index))
                .on_change(toggle);
            h_flex()
                .w_full()
                .h(dp(26.))
                .gap(dp(8.))
                .child(div().flex_1().min_w_0().overflow_hidden().font_family(code_font(cx)).child(checkbox))
                .child(small_text(choice.count.to_string(), colors.text_faint))
                .into_any_element()
        };
        self.found[positions].iter().map(row).collect()
    }
}

impl Render for FilterDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let every = |id: &'static str, label: &'static str, show: bool| {
            let dialog = cx.entity();
            dialog_button(Button::new(id).label(label), move |_, cx| {
                dialog.update(cx, |dialog, cx| {
                    dialog.found.clone().into_iter().for_each(|index| dialog.show(index, show));
                    cx.notify();
                });
            })
        };
        let buttons = h_flex().gap(dp(8.)).child(every("all", tr!("Show All"), true)).child(every(
            "none",
            tr!("Hide All"),
            false,
        ));
        let rows = uniform_list("values", self.found.len(), cx.processor(Self::rows)).size_full();
        v_flex()
            .text_size(TEXT)
            .gap(dp(12.))
            .child(text_field(&self.search).aria_label(tr!("Search")))
            .child(div().h(dp(300.)).p(dp(3.)).child(rows))
            .child(buttons)
    }
}
