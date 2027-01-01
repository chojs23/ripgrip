//! Everything that the user can set, on pages and by name. Every change takes effect at once.

mod format;
mod items;
mod proxy;
mod shortcuts;
mod themes;

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    AnyElement, App, Bounds, Context, Div, Entity, Focusable as _, FontWeight, Pixels, Rems, Role, ScrollHandle,
    SharedString, Stateful, Subscription, Window,
    assets::IconName,
    canvas,
    component::{
        ActiveTheme as _, Icon, WindowExt as _, h_flex,
        input::{InputEvent, InputState},
        v_flex,
    },
    div, point,
    prelude::{FluentBuilder as _, *},
    px,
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
    theme::{self, TEXT, dp, palette, pixels},
    updates::Updates,
    widgets::{help, icon_label, plain, small_text, spoken, text_field},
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
    Updates,
}

impl Page {
    const ALL: [Page; 11] = [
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
        Page::Updates,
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
            Page::Updates => tr!("Version and Updates"),
        }
    }

    fn icon(self) -> IconName {
        match self {
            Page::Appearance => IconName::Monitor,
            Page::Colors => IconName::Palette,
            Page::Tabs => IconName::PanelsTopLeft,
            Page::Editor => IconName::CodeXml,
            Page::Format => IconName::TextAlignStart,
            Page::Checks => IconName::ListChecks,
            Page::Data => IconName::Table,
            Page::Network => IconName::Globe,
            Page::Notifications => IconName::Bell,
            Page::Shortcuts => IconName::Keyboard,
            Page::Updates => IconName::Info,
        }
    }
}

const WIDTH: Rems = dp(1080.);
/// Also where the library puts the button that closes the dialog.
const HEADER_HEIGHT: Rems = dp(40.);

pub struct SettingsDialog {
    workspace: Entity<Workspace>,
    /// The one that the user works with.
    source: Option<Uuid>,
    page: Page,
    /// The setting that the user came for.
    marked: Option<&'static str>,
    scroll: ScrollHandle,
    /// Until the first frame, which brings it into view.
    marked_is_new: Rc<Cell<bool>>,
    search: Entity<InputState>,
    waiting: Option<Waiting>,
    text_font: FontChoice,
    code_font: FontChoice,
    colors: Vec<ColorChoice>,
    example: Example,
    error: Option<String>,
    _subscriptions: [Subscription; 2],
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
            let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("Find Setting")));
            let typed = cx.subscribe(&search, |form: &mut Self, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    form.waiting = None;
                    cx.notify();
                }
            });
            let item = at.and_then(|id| ITEMS.iter().find(|item| item.id == id));
            let page = if at == Some(Self::SHORTCUTS) { Page::Shortcuts } else { Page::Appearance };
            Self {
                workspace: workspace.clone(),
                source,
                page: item.map_or(page, |item| item.page),
                marked: item.map(|item| item.id),
                marked_is_new: Rc::new(Cell::new(true)),
                scroll: ScrollHandle::new(),
                search,
                waiting: None,
                text_font: items::text_font(window, cx),
                code_font: items::code_font(window, cx),
                colors: ColorChoice::all(window, cx),
                example: Example::new(workspace, window, cx),
                error: None,
                _subscriptions: [typed, cx.observe_global::<Updates>(|_, cx| cx.notify())],
            }
        });
        let focus = form.read(cx).search.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        window.open_dialog(cx, move |dialog, window, cx| {
            let room = window.viewport_size().width - pixels(dp(40.), cx);
            plain(dialog, WIDTH, cx)
                .max_w(room)
                .p_0()
                .bg(palette(cx).surface)
                // The tabs behind it have the same color.
                .border_color(palette(cx).control_edge)
                .child(form.clone())
                // Enter in the search field is no reason to close.
                .on_ok(|_, _, _| false)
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

    /// The field and the pages, at the left.
    fn sidebar(&self, is_searching: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let icon = |icon| Icon::new(icon).size(dp(15.)).text_color(colors.text_muted);
        let pages = Page::ALL.into_iter().enumerate().map(|(index, page)| {
            let is_shown = page == self.page && !is_searching;
            search_row(index, page.title().into(), is_shown, cx)
                .h(dp(28.))
                .on_click(cx.listener(move |form, _, window, cx| form.show_page(page, window, cx)))
                .child(icon(page.icon()))
                .child(page.title())
        });
        let title = div().font_weight(FontWeight::SEMIBOLD).child(tr!("Settings"));
        let search = text_field(&self.search).aria_label(tr!("Find Setting")).prefix(icon(IconName::Search));
        // The arrow keys in the field move through the pages.
        v_flex()
            .key_context(search_list::CONTEXT)
            .on_action(cx.listener(Self::on_key))
            .w(dp(210.))
            .flex_none()
            .h_full()
            .px(dp(10.))
            .pb(dp(10.))
            .bg(colors.frame)
            .border_r_1()
            .border_color(colors.border)
            // The dialog does not cut off what is in its corners.
            .rounded_l(cx.theme().radius_lg)
            .child(h_flex().h(HEADER_HEIGHT).flex_none().px(dp(8.)).child(title))
            .child(div().flex_none().pt(dp(4.)).pb(dp(10.)).child(search))
            .child(v_flex().id("pages").flex_1().min_h_0().overflow_y_scroll().gap(dp(2.)).children(pages))
    }

    fn item(&self, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let is_marked = self.marked == Some(item.id);
        let control = item.draw(self, cx);
        let help = item.help().map(|text| help(text, cx));
        let row = explained_row(item.id, item.name(), help);
        // Pictures need more room than there is beside the name.
        let row = row.when(item.is_gallery(), |row| row.flex_col().items_stretch().py(dp(10.)));
        row.when(is_marked, |row| row.relative().bg(palette(cx).selected_inactive).child(self.shows_itself()))
            .child(control)
            .into_any_element()
    }

    /// Scrolls down to the line that it is in, once.
    fn shows_itself(&self) -> impl IntoElement + use<> {
        let (scroll, is_new) = (self.scroll.clone(), self.marked_is_new.clone());
        let show = move |line: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            let below = line.bottom() - scroll.bounds().bottom();
            if is_new.take() && below > px(0.) {
                scroll.set_offset(scroll.offset() - point(px(0.), below + line.size.height));
                window.defer(cx, |window, _| window.refresh());
            }
        };
        canvas(show, |_, (), _, _| ()).absolute().size_full()
    }

    fn page(&self, cx: &mut Context<Self>) -> Vec<Card> {
        let mut cards: Vec<Card> = Vec::new();
        for item in ITEMS.iter().filter(|item| item.page == self.page) {
            let title = item.group();
            if cards.last().is_none_or(|card| card.title != title) {
                cards.push(Card { title, ..Card::default() });
            }
            let row = self.item(item, cx);
            cards.last_mut().expect("there is one now").rows.push(row);
        }
        if self.page == Page::Shortcuts {
            cards.extend(self.shortcuts(&|_, _| true, cx));
        }
        cards
    }

    /// Everything that fits what was typed, from all pages.
    fn found(&self, typed: &str, cx: &mut Context<Self>) -> Vec<Card> {
        let words: Vec<_> = typed.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let fits = |text: &str| {
            let text = text.to_lowercase();
            words.iter().all(|word| text.contains(word.as_str()))
        };
        let mut cards = Vec::new();
        for page in Page::ALL {
            let items = ITEMS.iter().filter(|item| item.page == page);
            let rows: Vec<_> = items.filter(|item| fits(&item.text())).map(|item| self.item(item, cx)).collect();
            if !rows.is_empty() {
                cards.push(Card { title: page.title(), help: None, rows });
            }
        }
        let commands = |command: &keys::Command, keys: &[String]| {
            let place = Page::Shortcuts.title();
            let names = format!("{} {}", command.name(), command.label);
            fits(&format!("{names} {} {} {place}", keys.join(" "), command.area.title()))
        };
        cards.extend(self.shortcuts(&commands, cx));
        cards
    }
}

/// Settings that belong together.
#[derive(Default)]
struct Card {
    /// Empty if they need none.
    title: &'static str,
    help: Option<AnyElement>,
    rows: Vec<AnyElement>,
}

impl Card {
    fn draw(self, cx: &App) -> Div {
        let colors = palette(cx);
        let edge = colors.control_edge.opacity(0.6);
        let title = (!self.title.is_empty()).then(|| {
            let title = spoken(self.title).font_weight(FontWeight::SEMIBOLD);
            h_flex().px(dp(2.)).gap(dp(6.)).child(title).children(self.help)
        });
        let rows = self
            .rows
            .into_iter()
            .enumerate()
            .map(|(index, row)| div().when(index > 0, |place| place.border_t_1().border_color(edge)).child(row));
        let rows = v_flex().rounded(dp(8.)).border_1().border_color(edge).bg(colors.popup).children(rows);
        v_flex().flex_none().gap(dp(8.)).children(title).child(rows)
    }
}

/// A line of a card, with the name at the left.
fn row(id: &'static str, name: impl Into<SharedString>) -> Stateful<Div> {
    explained_row(id, name, None::<Div>)
}

fn explained_row(id: &'static str, name: impl Into<SharedString>, help: Option<impl IntoElement>) -> Stateful<Div> {
    let name = div().min_w_0().truncate().child(name.into());
    let name = h_flex().flex_1().min_w_0().gap(dp(6.)).child(name).children(help);
    h_flex().id(id).min_h(dp(40.)).px(dp(12.)).gap(dp(8.)).rounded(dp(7.)).child(name)
}

impl Render for SettingsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_colors(window, cx);
        let colors = palette(cx);
        let typed = self.search.read(cx).value();
        let is_searching = !typed.trim().is_empty();
        let cards = if is_searching { self.found(&typed, cx) } else { self.page(cx) };
        let title = match is_searching {
            true if cards.is_empty() => tr!("Nothing found"),
            true => tr!("Found"),
            false => self.page.title(),
        };
        let theme = (self.page == Page::Colors && !is_searching).then(|| {
            let theme = crate::themes::chosen(theme::mode(cx), settings::settings(cx));
            let hint = tr!("Changing a color makes a copy of this built-in theme");
            let hint = theme.is_built_in().then(|| help(hint, cx));
            h_flex().gap(dp(6.)).child(small_text(theme.name, colors.text_muted)).children(hint)
        });
        let title = spoken(title).text_size(dp(16.)).font_weight(FontWeight::SEMIBOLD);
        let header = h_flex().h(HEADER_HEIGHT).flex_none().px(dp(20.)).gap(dp(10.)).child(title).children(theme);
        let cards = v_flex()
            // Another page starts at its top.
            .id(if is_searching { "found" } else { self.page.title() })
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(dp(20.))
            .pt(dp(4.))
            .pb(dp(20.))
            .gap(dp(18.))
            .children(cards.into_iter().map(|card| card.draw(cx)));
        // In a small window the settings need all of the room.
        let has_room = window.viewport_size().width > pixels(WIDTH, cx);
        let shows_example = self.page == Page::Format && !is_searching && has_room;
        let example = shows_example.then(|| self.example.draw(window, cx));
        let error = self.error.clone().map(|error| {
            let error = icon_label(IconName::CircleAlert, error, colors.danger);
            div().flex_none().px(dp(20.)).py(dp(8.)).border_t_1().border_color(colors.border).child(error)
        });
        let height = pixels(dp(620.), cx).min(window.viewport_size().height - pixels(dp(60.), cx));
        h_flex()
            .id("settings")
            .role(Role::Group)
            .aria_label(tr!("Settings"))
            .items_stretch()
            .h(height)
            .text_size(TEXT)
            .child(self.sidebar(is_searching, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(header)
                    .child(h_flex().flex_1().min_h_0().items_stretch().child(cards).children(example))
                    .children(error),
            )
    }
}
