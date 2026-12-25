//! Everything that the user can set, on pages and by name. Every change takes effect at once.

mod items;
mod shortcuts;

use gpui_kit::{
    AnyElement, App, Context, Div, Entity, Focusable as _, FontWeight, SharedString, Subscription, Window,
    assets::IconName,
    component::{
        WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    px,
};
use rdg_db::Settings;
use uuid::Uuid;

pub use self::items::{ITEMS, Item};
use self::shortcuts::Waiting;
use crate::{
    keys,
    search_list::{self, Key, search_row},
    settings,
    theme::{TEXT, palette},
    widgets::{dialog_button, icon_label, plain},
    workspace::Workspace,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Appearance,
    Tabs,
    Editor,
    Data,
    Shortcuts,
}

impl Page {
    const ALL: [Page; 5] = [Page::Appearance, Page::Tabs, Page::Editor, Page::Data, Page::Shortcuts];

    pub fn title(self) -> &'static str {
        match self {
            Page::Appearance => "Appearance",
            Page::Tabs => "Tabs",
            Page::Editor => "SQL Editor",
            Page::Data => "Data",
            Page::Shortcuts => "Shortcuts",
        }
    }
}

pub struct SettingsDialog {
    workspace: Entity<Workspace>,
    /// The one that the user works with.
    source: Option<Uuid>,
    page: Page,
    /// The setting that the user came for.
    marked: Option<&'static str>,
    search: Entity<InputState>,
    /// The command that the next key press is for.
    waiting: Option<Waiting>,
    error: Option<String>,
    _typed: Subscription,
}

impl SettingsDialog {
    /// Starts at the setting with the id `at`, or else on the first page.
    pub fn open(
        workspace: &Entity<Workspace>,
        source: Option<Uuid>,
        at: Option<&'static str>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let form = cx.new(|cx| {
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Find a setting or a command"));
            let typed = cx.subscribe(&search, |form: &mut Self, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    form.waiting = None;
                    cx.notify();
                }
            });
            let item = at.and_then(|id| ITEMS.iter().find(|item| item.id == id));
            Self {
                workspace: workspace.clone(),
                source,
                page: item.map_or(Page::Appearance, |item| item.page),
                marked: at,
                search,
                waiting: None,
                error: None,
                _typed: typed,
            }
        });
        let focus = form.read(cx).search.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        window.open_dialog(cx, move |dialog, _, cx| {
            let close = Button::new("close").label("Close").primary();
            let close = dialog_button(close, |window, cx| window.close_dialog(cx));
            plain(dialog, cx)
                .w(px(860.))
                .title("Settings")
                .child(form.clone())
                // Enter in the search field is no reason to close.
                .on_ok(|_, _, _| false)
                .footer(h_flex().justify_end().child(close))
        });
    }

    fn change(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        let saved = settings::change(&self.workspace, cx, change);
        self.error = saved.err().map(|error| format!("The settings could not be saved: {}", error.message));
        cx.notify();
    }

    fn show_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        (self.page, self.marked, self.waiting) = (page, None, None);
        self.search.update(cx, |search, cx| search.set_value("", window, cx));
        cx.notify();
    }

    fn on_key(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        let current = Page::ALL.iter().position(|page| *page == self.page).unwrap_or_default();
        self.show_page(Page::ALL[key.step(current, Page::ALL.len())], window, cx);
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn pages(&self, is_searching: bool, cx: &mut Context<Self>) -> Div {
        let pages = Page::ALL.into_iter().enumerate().map(|(index, page)| {
            let is_shown = page == self.page && !is_searching;
            search_row(index, page.title().into(), is_shown, cx)
                .on_click(cx.listener(move |form, _, window, cx| form.show_page(page, window, cx)))
                .child(page.title())
        });
        v_flex().w(px(170.)).flex_none().gap(px(2.)).children(pages)
    }

    fn item(&self, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let is_marked = self.marked == Some(item.id);
        let control = (item.control)(self, item.label, cx);
        row(item.label).when(is_marked, |row| row.bg(palette(cx).selected_inactive)).child(control).into_any_element()
    }

    fn page(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let items = ITEMS.iter().filter(|item| item.page == self.page);
        let mut lines: Vec<_> = items.map(|item| self.item(item, cx)).collect();
        if self.page == Page::Shortcuts {
            lines.extend(self.shortcuts(&|_, _| true, cx));
        }
        lines
    }

    /// Everything that fits what was typed, from all pages.
    fn found(&self, typed: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let words: Vec<_> = typed.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let fits = |text: &str| {
            let text = text.to_lowercase();
            words.iter().all(|word| text.contains(word.as_str()))
        };
        let mut lines = Vec::new();
        for page in Page::ALL {
            let items = ITEMS.iter().filter(|item| item.page == page);
            let items: Vec<_> = items.filter(|item| fits(&item.text())).map(|item| self.item(item, cx)).collect();
            if !items.is_empty() {
                lines.push(heading(page.title()));
                lines.extend(items);
            }
        }
        let commands = |command: &keys::Command, key: &str| {
            let place = Page::Shortcuts.title();
            fits(&format!("{} {key} {} {place}", command.label, command.area.title()))
        };
        lines.extend(self.shortcuts(&commands, cx));
        lines
    }
}

/// A line of the form, with the name at the left.
fn row(name: impl Into<SharedString>) -> Div {
    let name = div().flex_1().min_w_0().truncate().child(name.into());
    h_flex().min_h(px(32.)).flex_none().px(px(8.)).gap(px(8.)).rounded(px(5.)).child(name)
}

fn heading(text: &'static str) -> AnyElement {
    div().pt(px(8.)).px(px(8.)).font_weight(FontWeight::SEMIBOLD).child(text).into_any_element()
}

impl Render for SettingsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let typed = self.search.read(cx).value();
        let is_searching = !typed.trim().is_empty();
        let lines = if is_searching { self.found(&typed, cx) } else { self.page(cx) };
        let is_empty = lines.is_empty();
        let lines = v_flex()
            // Another page starts at its top.
            .id(if is_searching { "found" } else { self.page.title() })
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .pr(px(12.))
            .children(lines)
            .when(is_empty, |list| {
                list.child(div().px(px(8.)).py(px(6.)).text_color(colors.text_muted).child("Nothing found"))
            });
        // The arrow keys in the field move through the pages.
        let search = div()
            .key_context(search_list::CONTEXT)
            .on_action(cx.listener(Self::on_key))
            .child(Input::new(&self.search).aria_label("Find Setting"));
        let height = px(440.).min(window.viewport_size().height - px(190.));
        let error = self.error.clone().map(|error| icon_label(IconName::CircleAlert, error, colors.danger));
        let pages = self.pages(is_searching, cx);
        v_flex()
            .text_size(TEXT)
            .gap(px(10.))
            .child(search)
            .child(h_flex().items_stretch().h(height).gap(px(14.)).child(pages).child(lines))
            .children(error)
    }
}
