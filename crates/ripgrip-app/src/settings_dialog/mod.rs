//! Everything that the user can set, on pages and by name. Every change takes effect at once.

mod format;
mod items;
mod proxy;
mod shortcuts;

use gpui_kit::{
    AnyElement, App, Context, Div, Entity, Focusable as _, FontWeight, Rems, SharedString, Subscription, Window,
    assets::IconName,
    component::{
        ActiveTheme as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{Proxy, Settings};
use uuid::Uuid;

pub use self::items::{ITEMS, Item};
use self::{
    format::Example,
    items::{ColorChoice, FontChoice},
    shortcuts::Waiting,
};
use crate::{
    keys,
    language::{self, tr},
    search_list::{self, Key, search_row},
    settings,
    theme::{SMALL_TEXT, TEXT, dp, palette, pixels},
    widgets::{dialog_button, icon_label, plain, spoken},
    workspace::Workspace,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Appearance,
    Colors,
    Tabs,
    Editor,
    Format,
    Checks,
    Data,
    Network,
    Notifications,
    Shortcuts,
}

impl Page {
    const ALL: [Page; 10] = [
        Page::Appearance,
        Page::Colors,
        Page::Tabs,
        Page::Editor,
        Page::Format,
        Page::Checks,
        Page::Data,
        Page::Network,
        Page::Notifications,
        Page::Shortcuts,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Page::Appearance => tr!("Appearance"),
            Page::Colors => tr!("Colors"),
            Page::Tabs => tr!("Tabs"),
            Page::Editor => tr!("SQL Editor"),
            Page::Format => tr!("SQL Format"),
            Page::Checks => tr!("SQL Checks"),
            Page::Data => tr!("Data"),
            Page::Network => tr!("Network"),
            Page::Notifications => tr!("Notifications"),
            Page::Shortcuts => tr!("Shortcuts"),
        }
    }
}

const WIDTH: Rems = dp(980.);

pub struct SettingsDialog {
    workspace: Entity<Workspace>,
    /// The one that the user works with.
    source: Option<Uuid>,
    page: Page,
    /// The setting that the user came for.
    marked: Option<&'static str>,
    search: Entity<InputState>,
    waiting: Option<Waiting>,
    /// Only the commands with this key are listed.
    found_key: Option<String>,
    text_font: FontChoice,
    code_font: FontChoice,
    colors: Vec<ColorChoice>,
    example: Example,
    error: Option<String>,
    _typed: Subscription,
}

impl SettingsDialog {
    pub const SHORTCUTS: &'static str = "shortcuts";

    /// Starts at the setting with the id `at`, or with those of `Self::SHORTCUTS`, or else on the
    /// first page.
    pub fn open(
        workspace: &Entity<Workspace>,
        source: Option<Uuid>,
        at: Option<&'static str>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let form = cx.new(|cx| {
            let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("Find a setting or a command")));
            let typed = cx.subscribe(&search, |form: &mut Self, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    (form.waiting, form.found_key) = (None, None);
                    cx.notify();
                }
            });
            let item = at.and_then(|id| ITEMS.iter().find(|item| item.id == id));
            let page = if at == Some(Self::SHORTCUTS) { Page::Shortcuts } else { Page::Appearance };
            Self {
                workspace: workspace.clone(),
                source,
                page: item.map_or(page, |item| item.page),
                marked: at,
                search,
                waiting: None,
                found_key: None,
                text_font: items::text_font(window, cx),
                code_font: items::code_font(window, cx),
                colors: ColorChoice::all(window, cx),
                example: Example::new(workspace, window, cx),
                error: None,
                _typed: typed,
            }
        });
        let focus = form.read(cx).search.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        window.open_dialog(cx, move |dialog, window, cx| {
            let close = Button::new("close").label(tr!("Close")).primary();
            let close = dialog_button(close, |window, cx| window.close_dialog(cx));
            let room = window.viewport_size().width - pixels(dp(40.), cx);
            plain(dialog, WIDTH, cx)
                .max_w(room)
                .title(tr!("Settings"))
                .child(form.clone())
                // Enter in the search field is no reason to close.
                .on_ok(|_, _, _| false)
                .footer(h_flex().justify_end().child(close))
        });
    }

    fn change(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        let saved = settings::change(&self.workspace, cx, change);
        self.error = saved
            .err()
            .map(|error| tr!("The settings could not be saved: {error}", error = language::message(&error.message)));
        cx.notify();
    }

    /// Whoever does not want that does not want those that are there either.
    fn keep_old_rows(&mut self, on: bool, cx: &mut Context<Self>) {
        self.change(|settings| settings.keeps_old_rows = on, cx);
        if !on && let Err(error) = self.workspace.read(cx).store.forget_changes(None) {
            self.error = Some(language::message(&error.message).into_owned());
        }
    }

    /// The password only counts if somebody has typed one.
    fn set_proxy(&mut self, proxy: Option<Proxy>, password: Option<String>, cx: &mut Context<Self>) {
        let needs_password = proxy.as_ref().is_some_and(|proxy| !proxy.user.is_empty());
        self.change(|settings| settings.proxy = proxy, cx);
        let backend = &self.workspace.read(cx).backend;
        let kept = match password.filter(|password| !password.is_empty()) {
            _ if !needs_password => backend.set_proxy_password(None),
            Some(password) => backend.set_proxy_password(Some(&password)),
            None => return,
        };
        if let Err(error) = kept {
            self.error = Some(language::message(&error.message).into_owned());
        }
    }

    fn show_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        (self.page, self.marked, self.waiting, self.found_key) = (page, None, None, None);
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
        v_flex().w(dp(170.)).flex_none().gap(dp(2.)).children(pages)
    }

    fn item(&self, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let is_marked = self.marked == Some(item.id);
        let control = item.draw(self, cx);
        row(item.name()).when(is_marked, |row| row.bg(palette(cx).selected_inactive)).child(control).into_any_element()
    }

    fn page(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let items = ITEMS.iter().filter(|item| item.page == self.page);
        let mut lines: Vec<_> = items.map(|item| self.item(item, cx)).collect();
        if self.page == Page::Colors {
            let what = match cx.theme().is_dark() {
                true => tr!("These are for the dark theme. The other one has its own."),
                false => tr!("These are for the light theme. The other one has its own."),
            };
            lines.insert(0, note(what, cx));
        }
        if self.page == Page::Checks {
            let what = tr!("The editor underlines these while you type. Turn off what you do not want to see.");
            lines.insert(0, note(what, cx));
        }
        if self.page == Page::Data {
            let what =
                tr!("Numbers and dates only look different. Editing and copying use what the database has sent.");
            lines.push(note(what, cx));
        }
        if self.page == Page::Notifications {
            let what = tr!("The system shows these while you are in another app. It may ask you first if it should.");
            lines.push(note(what, cx));
        }
        if self.page == Page::Shortcuts {
            lines.extend(self.shortcuts(&|_, _| true, cx));
        }
        lines
    }

    /// Everything that fits what was typed, from all pages.
    fn found(&self, typed: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if let Some(key) = &self.found_key {
            return self.shortcuts(&|_, keys| keys.contains(key), cx);
        }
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
        let commands = |command: &keys::Command, keys: &[String]| {
            let place = Page::Shortcuts.title();
            let names = format!("{} {}", command.name(), command.label);
            fits(&format!("{names} {} {} {place}", keys.join(" "), command.area.title()))
        };
        lines.extend(self.shortcuts(&commands, cx));
        lines
    }
}

/// A line of the form, with the name at the left.
fn row(name: impl Into<SharedString>) -> Div {
    let name = div().flex_1().min_w_0().truncate().child(name.into());
    h_flex().min_h(dp(32.)).flex_none().px(dp(8.)).gap(dp(8.)).rounded(dp(5.)).child(name)
}

fn note(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    let note = spoken(text).px(dp(8.)).py(dp(6.)).text_size(SMALL_TEXT).text_color(palette(cx).text_muted);
    note.into_any_element()
}

fn heading(text: &'static str) -> AnyElement {
    spoken(text).pt(dp(8.)).px(dp(8.)).font_weight(FontWeight::SEMIBOLD).into_any_element()
}

impl Render for SettingsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_colors(window, cx);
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
            .pr(dp(12.))
            .children(lines)
            .when(is_empty, |list| list.child(note(tr!("Nothing found"), cx)));
        // The arrow keys in the field move through the pages.
        let search = h_flex()
            .gap(dp(8.))
            .key_context(search_list::CONTEXT)
            .on_action(cx.listener(Self::on_key))
            .child(div().flex_1().child(Input::new(&self.search).aria_label(tr!("Find Setting"))))
            .child(self.key_search_button(cx));
        let height = pixels(dp(440.), cx).min(window.viewport_size().height - pixels(dp(190.), cx));
        let error = self.error.clone().map(|error| icon_label(IconName::CircleAlert, error, colors.danger));
        let pages = self.pages(is_searching, cx);
        // In a small window the settings need all of the room.
        let has_room = window.viewport_size().width > pixels(WIDTH, cx);
        let shows_example = self.page == Page::Format && !is_searching && has_room;
        let example = shows_example.then(|| self.example.draw(window, cx));
        v_flex()
            .text_size(TEXT)
            .gap(dp(10.))
            .child(search)
            .child(h_flex().items_stretch().h(height).gap(dp(14.)).child(pages).child(lines).children(example))
            .children(error)
    }
}
