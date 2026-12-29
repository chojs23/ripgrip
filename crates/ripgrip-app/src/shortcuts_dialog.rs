//! All commands that have a key, to look one up or to learn them.

use gpui_kit::{
    App, Context, Entity, Focusable as _, FontWeight, Subscription, Window,
    component::{
        WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{InputEvent, InputState},
        kbd::Kbd,
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::*,
};

use crate::{
    keys::{self, Area},
    language::tr,
    settings::settings,
    theme::{TEXT, dp, palette},
    widgets::{dialog_button, plain, spoken, text_field},
};

pub struct ShortcutsDialog {
    search: Entity<InputState>,
    _typed: Subscription,
}

impl ShortcutsDialog {
    /// `on_change` is for the button that leads to where the keys can be changed.
    pub fn open(on_change: impl Fn(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) {
        let dialog = cx.new(|cx| {
            let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("Find a command or a key")));
            let typed = cx.subscribe(&search, |_: &mut Self, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            Self { search, _typed: typed }
        });
        let focus = dialog.read(cx).search.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        let on_change = std::rc::Rc::new(on_change);
        window.open_dialog(cx, move |view, _, cx| {
            let on_change = on_change.clone();
            let change = dialog_button(Button::new("change").label(tr!("Change Shortcuts…")), move |window, cx| {
                window.close_dialog(cx);
                on_change(window, cx);
            });
            let close = Button::new("close").label(tr!("Close")).primary();
            let close = dialog_button(close, |window, cx| window.close_dialog(cx));
            plain(view, dp(860.), cx)
                .title(tr!("Keyboard Shortcuts"))
                .child(dialog.clone())
                // Enter in the search field is no reason to close.
                .on_ok(|_, _, _| false)
                .footer(h_flex().justify_between().child(change).child(close))
        });
    }
}

impl Render for ShortcutsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let typed = self.search.read(cx).value().to_lowercase();
        let mut areas = Vec::new();
        for area in Area::ALL {
            let commands = keys::commands(cx).iter().filter(|command| command.area == area).filter_map(|command| {
                let keys = keys::keys_of(command, settings(cx), cx);
                let labels: Vec<_> = keys.iter().map(|key| keys::label(key, cx)).collect();
                // The English name helps those who know it from elsewhere.
                let text = format!("{} {} {}", command.name(), command.label, labels.join(" ")).to_lowercase();
                let fits = !keys.is_empty() && typed.split_whitespace().all(|word| text.contains(word));
                fits.then(|| (command.name(), labels))
            });
            let lines: Vec<_> = commands
                .map(|(name, keys)| {
                    h_flex()
                        // Two of them side by side, with room between them.
                        .w(gpui_kit::relative(0.47))
                        .min_h(dp(28.))
                        .gap(dp(6.))
                        .child(div().flex_1().min_w_0().truncate().child(name))
                        .children(keys.into_iter().map(|key| Kbd::label(key).outline()))
                })
                .collect();
            if !lines.is_empty() {
                let title = div().pt(dp(8.)).font_weight(FontWeight::SEMIBOLD).child(area.title());
                areas.push(title.into_any_element());
                areas.push(h_flex().flex_wrap().justify_between().children(lines).into_any_element());
            }
        }
        let nothing = areas.is_empty().then(|| spoken(tr!("Nothing found")).text_color(colors.text_muted));
        v_flex().text_size(TEXT).gap(dp(8.)).child(text_field(&self.search).aria_label(tr!("Search"))).child(
            v_flex().id("shortcuts").h(dp(440.)).pr(dp(12.)).overflow_y_scrollbar().children(areas).children(nothing),
        )
    }
}
