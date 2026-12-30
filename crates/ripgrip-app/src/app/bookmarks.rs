//! The bookmarks of the user, and the panel that lists them.

use std::ops::Range;

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, Global, Role, ScrollStrategy,
    Subscription, UniformListScrollHandle, Window,
    base::TestSupportExt as _,
    component::{
        menu::{ContextMenuExt as _, PopupMenuItem},
        scroll::{ScrollableElement as _, ScrollbarAxis},
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    uniform_list,
};
use ripgrip_db::{Bookmark, MarkedLine, Panel, SavedTab, Store, sort_bookmarks};

use crate::{
    action::Action,
    app::tab,
    keys::bind,
    language::tr,
    line_dialog::ask_for_text,
    panel::panel_bar,
    theme::{self, TEXT, dp, palette},
    widgets::{TreeRow, tree_list, tree_row},
    workspace::Workspace,
};

/// All windows show the same ones.
#[derive(Default)]
pub struct Bookmarks {
    list: Vec<Bookmark>,
    /// Missing if the file could not be read. It must not be overwritten then.
    store: Option<Store>,
}

impl Global for Bookmarks {}

impl Bookmarks {
    pub fn load(store: &Store, cx: &mut App) -> ripgrip_db::Result<()> {
        let list = store.load_bookmarks()?;
        cx.set_global(Self { list, store: Some(store.clone()) });
        Ok(())
    }

    pub fn all(cx: &App) -> &[Bookmark] {
        cx.try_global::<Self>().map(|bookmarks| &*bookmarks.list).unwrap_or_default()
    }

    pub fn change(cx: &mut App, change: impl FnOnce(&mut Vec<Bookmark>)) -> ripgrip_db::Result<()> {
        let bookmarks = cx.default_global::<Self>();
        change(&mut bookmarks.list);
        sort_bookmarks(&mut bookmarks.list);
        Self::save(cx)
    }

    pub fn save(cx: &App) -> ripgrip_db::Result<()> {
        let Some(Self { list, store: Some(store) }) = cx.try_global::<Self>() else { return Ok(()) };
        store.save_bookmarks(list)
    }

    /// The marked lines in the text of a tab.
    pub fn lines_of(tab: &SavedTab, cx: &App) -> Vec<MarkedLine> {
        let own = Self::all(cx).iter().filter(|bookmark| bookmark.tab.is_same_as(tab));
        own.filter_map(|bookmark| bookmark.line.clone()).collect()
    }

    /// Takes over where the lines of a tab are after an edit. That goes to disk with the next
    /// change of the bookmarks or at the end, as every new line would write the file otherwise.
    pub fn moved(tab: &SavedTab, lines: Vec<MarkedLine>, cx: &mut App) {
        let known = Self::lines_of(tab, cx);
        if known == lines || known.len() != lines.len() {
            return;
        }
        let list = &mut cx.default_global::<Self>().list;
        let own = list.iter_mut().filter(|bookmark| bookmark.tab.is_same_as(tab)).filter_map(|b| b.line.as_mut());
        own.zip(lines).for_each(|(line, now)| *line = now);
        sort_bookmarks(list);
    }
}

const CONTEXT: &str = "Bookmarks";

#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = bookmarks, no_json)]
enum Key {
    Previous,
    Next,
    Open,
    EditNote,
    Remove,
}

pub fn bind_keys(cx: &mut App) {
    bind("up", Key::Previous, Some(CONTEXT), cx);
    bind("down", Key::Next, Some(CONTEXT), cx);
    bind("enter", Key::Open, Some(CONTEXT), cx);
    bind("f2", Key::EditNote, Some(CONTEXT), cx);
    bind("delete", Key::Remove, Some(CONTEXT), cx);
    // The usual key for it on a Mac.
    bind("backspace", Key::Remove, Some(CONTEXT), cx);
}

pub struct BookmarkList {
    workspace: Entity<Workspace>,
    selected: usize,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    _changed: [Subscription; 2],
}

impl EventEmitter<Action> for BookmarkList {}

impl Focusable for BookmarkList {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl BookmarkList {
    pub fn new(workspace: &Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let changed =
            [cx.observe_global::<Bookmarks>(|_, cx| cx.notify()), cx.observe(workspace, |_, _, cx| cx.notify())];
        let (focus, scroll) = (cx.focus_handle(), UniformListScrollHandle::new());
        Self { workspace: workspace.clone(), selected: 0, focus, scroll, _changed: changed }
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = index.min(Bookmarks::all(cx).len().saturating_sub(1));
        self.scroll.scroll_to_item(self.selected, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn on_key(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        match key {
            Key::Previous => self.select(self.selected.saturating_sub(1), cx),
            Key::Next => self.select(self.selected + 1, cx),
            _ => self.act(*key, self.selected, window, cx),
        }
    }

    /// Does something with one of the bookmarks.
    fn act(&mut self, key: Key, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bookmark) = Bookmarks::all(cx).get(index).cloned() else { return };
        match key {
            Key::Open => cx.emit(Action::OpenBookmark(bookmark)),
            Key::Remove => {
                let removed = Bookmarks::change(cx, |list| drop(list.remove(index)));
                self.report(removed, cx);
            }
            Key::EditNote => {
                let (this, now) = (cx.weak_entity(), bookmark.note.clone());
                ask_for_text(tr!("Note of the Bookmark"), tr!("Note"), now, window, cx, move |note, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        let changed = Bookmarks::change(cx, |list| {
                            let same = list.iter_mut().filter(|other| other.is_at(&bookmark));
                            same.for_each(|bookmark| bookmark.note = note.trim().to_owned());
                        });
                        this.report(changed, cx);
                    });
                });
            }
            Key::Previous | Key::Next => {}
        }
    }

    fn report(&self, result: ripgrip_db::Result<()>, cx: &mut Context<Self>) {
        if let Err(error) = result {
            cx.emit(Action::error(error.message));
        }
    }

    /// The label and the detail of a line.
    fn texts(&self, Bookmark { tab, line, note }: &Bookmark, cx: &App) -> Option<(String, String)> {
        // Its data source is always there, as its bookmarks leave together with it.
        let source = self.workspace.read(cx).source(tab.source)?;
        let source = tab.database.as_deref().map_or_else(|| source.clone(), |name| source.for_database(name));
        let [name, _, with_source, _] = tab::names(&tab.content, &source);
        let place = match line {
            Some(line) => format!("{name}:{}", line.number + 1),
            None => with_source.clone(),
        };
        let what = line.as_ref().map(|line| line.text.clone()).filter(|text| !text.is_empty());
        Some(match (note.is_empty(), what) {
            (true, Some(text)) => (text, place),
            (true, None) => (name, with_source),
            (false, Some(text)) => (note.clone(), format!("{place}  {text}")),
            (false, None) => (note.clone(), place),
        })
    }

    fn row(&self, index: usize, focused: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let colors = palette(cx);
        let bookmark = Bookmarks::all(cx).get(index)?;
        let (label, detail) = self.texts(bookmark, cx)?;
        let source = self.workspace.read(cx).source(bookmark.tab.source)?;
        let row = TreeRow {
            index,
            depth: 0,
            open: None,
            icon: tab::icon(&bookmark.tab.content).into(),
            mark: None,
            is_connected: false,
            tint: source.color.map_or(colors.text_muted, theme::source_color),
            label: label.into(),
            found: Vec::new(),
            badge: None,
            detail: detail.into(),
            is_message: false,
            selected: index == self.selected,
            focused,
        };
        let (list, focus) = (cx.weak_entity(), self.focus.clone());
        let row = tree_row(row, Box::new(|_, _, _| {}), cx)
            .on_click(cx.listener(move |list, _, window, cx| {
                list.select(index, cx);
                list.act(Key::Open, index, window, cx);
            }))
            .context_menu(move |menu, _, _| {
                let menu = menu.action_context(focus.clone());
                let item = |label: &'static str, key: Key| {
                    let list = list.clone();
                    PopupMenuItem::new(label).action(Box::new(key)).on_click(move |_: &ClickEvent, window, cx| {
                        let _ = list.update(cx, |list, cx| list.act(key, index, window, cx));
                    })
                };
                menu.item(item(tr!("Open"), Key::Open))
                    .item(item(tr!("Edit Note…"), Key::EditNote))
                    .separator()
                    .item(item(tr!("Remove"), Key::Remove))
            });
        Some(div().w_full().px(dp(6.)).child(row).into_any_element())
    }
}

impl Render for BookmarkList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = Bookmarks::all(cx).len();
        self.selected = self.selected.min(count.saturating_sub(1));
        let rows = cx.processor(|list, range: Range<usize>, window, cx| {
            let focused = list.focus.is_focused(window);
            range.filter_map(|index| list.row(index, focused, cx)).collect::<Vec<_>>()
        });
        let empty = tr!("No bookmarks");
        let empty = div().p(dp(12.)).text_color(palette(cx).text_faint).child(empty);
        let list = uniform_list("lines", count, rows);
        let lines = Bookmarks::all(cx).iter().map(|bookmark| {
            let (label, detail) = self.texts(bookmark, cx).unwrap_or_default();
            (0, label, detail)
        });
        let list = tree_list(list, lines, &self.scroll, window, cx);
        let list = div()
            .id("bookmarks")
            .role(Role::Tree)
            .aria_label(tr!("Bookmarks"))
            .test_support()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_key))
            .flex_1()
            .min_h_0()
            .pt(dp(4.))
            .map(|area| if count == 0 { area.child(empty) } else { area.child(list) })
            .scrollbar(&self.scroll, ScrollbarAxis::Both);
        v_flex().size_full().text_size(TEXT).child(panel_bar(Panel::Bookmarks, [], cx)).child(list)
    }
}
