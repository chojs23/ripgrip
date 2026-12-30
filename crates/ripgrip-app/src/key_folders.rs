//! The folders of a Redis database: its keys, grouped by the parts of their names.
//!
//! This only leads to keys. The list next to it shows them, and everything that can be done with
//! keys is done there.

use std::{collections::HashSet, ops::Range, rc::Rc};

use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, FontWeight, MouseButton, MouseDownEvent, Role,
    ScrollStrategy, SharedString, UniformListScrollHandle, Window,
    assets::IconName,
    component::{
        Sizable as _,
        button::Button,
        h_flex,
        scroll::{ScrollableElement as _, ScrollbarAxis},
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    uniform_list,
};
use ripgrip_db::{
    DataSource,
    key_folders::{Folder, pattern},
};

use crate::{
    action::{Action, grouped},
    backend::{Backend, Command, Event, SessionHandle},
    journal::Journal,
    keys::bind,
    language::{counted, tr},
    theme::{dp, palette},
    widgets::{
        TreeRow, error_bar, icon_button, show_start, small_text, spinner, tinted_icon_button, toolbar, tree_list,
        tree_row,
    },
};

const CONTEXT: &str = "KeyFolders";

#[derive(Debug, Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(namespace = key_folders, no_json)]
enum Key {
    Previous,
    Next,
    Unfold,
    Fold,
}

pub fn bind_keys(cx: &mut App) {
    bind("up", Key::Previous, Some(CONTEXT), cx);
    bind("down", Key::Next, Some(CONTEXT), cx);
    bind("right", Key::Unfold, Some(CONTEXT), cx);
    bind("left", Key::Fold, Some(CONTEXT), cx);
}

/// The user wants to see the keys that match this pattern.
pub struct FolderChosen(pub String);

pub struct KeyFolders {
    source: DataSource,
    session: SessionHandle,
    /// All keys that were read so far.
    all: Folder,
    /// Where the server has to go on, if there are more.
    next: Option<Vec<u8>>,
    state: State,
    error: Option<String>,
    /// A folder is known by the pattern that finds its keys.
    expanded: HashSet<String>,
    selected: String,
    /// The visible lines. There can be very many, so they are only made again after a change.
    nodes: Rc<Vec<Node>>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Nobody has wanted to see the folders yet.
    New,
    /// The next answer takes the place of what is there.
    Starting,
    /// The next answer adds to it.
    GoingOn,
    Idle,
}

struct Node {
    pattern: String,
    label: SharedString,
    depth: usize,
    open: Option<bool>,
    keys: u64,
}

impl EventEmitter<Action> for KeyFolders {}
impl EventEmitter<FolderChosen> for KeyFolders {}

impl KeyFolders {
    pub fn new(
        backend: &Backend,
        journal: Entity<Journal>,
        source: &DataSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            source: source.clone(),
            session: backend.session_in(journal, source, window, cx, Self::on_event),
            all: Folder::default(),
            next: None,
            state: State::New,
            error: None,
            expanded: HashSet::new(),
            selected: String::new(),
            nodes: Rc::default(),
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// Goes on with changed settings.
    pub fn set_source(&mut self, backend: &Backend, source: &DataSource, window: &Window, cx: &mut Context<Self>) {
        self.session = backend.session_in(self.session.journal.clone(), source, window, cx, Self::on_event);
        self.source = source.clone();
        self.state = State::New;
    }

    /// Reads the keys, if that has not happened yet.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        if self.state == State::New {
            self.reload(cx);
        }
    }

    /// Reads the keys again. What is there stays until then.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, State::New | State::Idle) {
            self.read(State::Starting, None, cx);
        }
    }

    fn read(&mut self, state: State, from: Option<Vec<u8>>, cx: &mut Context<Self>) {
        (self.state, self.error) = (state, None);
        self.session.send(Command::ReadFolders(from));
        cx.notify();
    }

    fn on_event(&mut self, event: Event, _: &mut Window, cx: &mut Context<Self>) {
        let Event::Folders(result) = event else { return };
        match result {
            Ok((found, next)) => {
                match self.state {
                    State::GoingOn => self.all.merge(found),
                    _ => self.all = found,
                }
                self.next = next;
                self.rebuild();
            }
            Err(error) => {
                if let Some(secret) = error.missing_secret() {
                    cx.emit(Action::AskPassword(self.source.id, secret));
                }
                self.error = Some(error.message);
            }
        }
        self.state = State::Idle;
        cx.notify();
    }

    /// Follows what was done to keys, without reading all of them again.
    pub fn changed(&mut self, gone: &[Vec<u8>], new: Option<&[u8]>, cx: &mut Context<Self>) {
        if self.state == State::New {
            return;
        }
        gone.iter().for_each(|key| self.all.remove(key));
        new.into_iter().for_each(|key| self.all.add(key));
        self.rebuild();
        cx.notify();
    }

    /// Marks the folder whose keys are in the list, if it is one.
    pub fn show(&mut self, pattern: &str, cx: &mut Context<Self>) {
        self.selected = pattern.to_owned();
        cx.notify();
    }

    fn rebuild(&mut self) {
        fn below(folder: &Folder, parent: &str, depth: usize, expanded: &HashSet<String>, nodes: &mut Vec<Node>) {
            for (name, folder) in &folder.folders {
                let pattern = pattern(parent, name);
                let open = (!folder.folders.is_empty()).then(|| expanded.contains(&pattern));
                let label = if name.is_empty() { tr!("(no name)").into() } else { name.clone().into() };
                nodes.push(Node { pattern: pattern.clone(), label, depth, open, keys: folder.keys });
                if open == Some(true) {
                    below(folder, &pattern, depth + 1, expanded, nodes);
                }
            }
        }
        let all =
            Node { pattern: String::new(), label: tr!("All Keys").into(), depth: 0, open: None, keys: self.all.keys };
        let mut nodes = vec![all];
        below(&self.all, "", 0, &self.expanded, &mut nodes);
        self.nodes = Rc::new(nodes);
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        let pattern = self.nodes[index].pattern.clone();
        if pattern != self.selected {
            self.selected = pattern.clone();
            cx.emit(FolderChosen(pattern));
        }
        cx.notify();
    }

    fn toggle(&mut self, index: usize, cx: &mut Context<Self>) {
        let pattern = &self.nodes[index].pattern;
        if !self.expanded.remove(pattern) {
            self.expanded.insert(pattern.clone());
        }
        self.rebuild();
        cx.notify();
    }

    fn on_key(&mut self, key: &Key, _: &mut Window, cx: &mut Context<Self>) {
        let nodes = self.nodes.clone();
        // The list can show a pattern that is no folder.
        let Some(index) = nodes.iter().position(|node| node.pattern == self.selected) else {
            if !nodes.is_empty() {
                self.select(0, cx);
            }
            return;
        };
        match (key, nodes[index].open) {
            (Key::Previous, _) => self.select(index.saturating_sub(1), cx),
            (Key::Next, _) | (Key::Unfold, Some(true)) => self.select((index + 1).min(nodes.len() - 1), cx),
            (Key::Unfold, Some(false)) | (Key::Fold, Some(true)) => self.toggle(index, cx),
            (Key::Unfold, None) => {}
            (Key::Fold, _) => {
                if let Some(parent) = nodes[..index].iter().rposition(|node| node.depth < nodes[index].depth) {
                    self.select(parent, cx);
                }
            }
        }
        if let Some(node) = nodes.iter().find(|node| node.pattern == self.selected) {
            show_start(&self.scroll, node.depth, cx);
        }
    }

    fn rows(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let focused = self.focus.is_focused(window);
        let row = |index| div().w_full().px(dp(6.)).child(self.row(index, focused, cx)).into_any_element();
        range.map(row).collect()
    }

    fn row(&self, index: usize, focused: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let node = &self.nodes[index];
        let row = TreeRow {
            index,
            depth: node.depth,
            open: node.open,
            icon: if node.pattern.is_empty() { IconName::Database } else { IconName::Folder }.into(),
            mark: None,
            is_connected: false,
            tint: colors.text_muted,
            label: node.label.clone(),
            found: Vec::new(),
            badge: None,
            detail: grouped(node.keys).into(),
            is_message: false,
            selected: node.pattern == self.selected,
            focused,
        };
        let toggle = cx.listener(move |folders, _: &gpui_kit::ClickEvent, _, cx| {
            cx.stop_propagation();
            folders.toggle(index, cx);
        });
        let has_folders = node.open.is_some();
        tree_row(row, Box::new(toggle), cx)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |folders, _: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    folders.focus.focus(window, cx);
                    folders.select(index, cx);
                }),
            )
            .on_click(cx.listener(move |folders, event: &gpui_kit::ClickEvent, _, cx| {
                if event.click_count() == 2 && has_folders {
                    folders.toggle(index, cx);
                }
            }))
    }
}

impl Render for KeyFolders {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let busy = !matches!(self.state, State::Idle | State::New);
        let reload = icon_button(IconName::RefreshCw, tr!("Reload Folders"), !busy, cx);
        let cancel = tinted_icon_button(IconName::Square, tr!("Cancel"), true, colors.danger, cx);
        let header = toolbar(cx)
            .child(div().flex_1().pl(dp(4.)).font_weight(FontWeight::SEMIBOLD).child(tr!("Folders")))
            .when(busy, |bar| {
                bar.child(spinner(cx)).child(cancel.on_click(cx.listener(|folders, _, _, _| folders.session.cancel())))
            })
            .when(!busy, |bar| bar.child(reload.on_click(cx.listener(|folders, _, _, cx| folders.reload(cx)))));
        // To read a large database takes long and is work for the server, so the user decides.
        let more = self.next.clone().map(|from| {
            let button = Button::new("more-keys").label(tr!("Read More")).small().loading(busy);
            let text = tr!("First {keys}", keys = counted(grouped(self.all.keys), "key"));
            h_flex()
                .p(dp(8.))
                .gap(dp(8.))
                .border_t_1()
                .border_color(colors.border)
                .child(div().flex_1().min_w_0().overflow_hidden().child(small_text(text, colors.text_muted)))
                .child(button.on_click(cx.listener(move |folders, _, _, cx| {
                    if folders.state == State::Idle {
                        folders.read(State::GoingOn, Some(from.clone()), cx);
                    }
                })))
        });
        let list = uniform_list("folders", self.nodes.len(), cx.processor(Self::rows));
        let lines = self.nodes.iter().map(|node| (node.depth, &node.label, grouped(node.keys)));
        let list = tree_list(list, lines, &self.scroll, window, cx);
        let tree = div()
            .id("key-folders")
            .role(Role::Tree)
            .aria_label(tr!("Folders"))
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_key))
            .flex_1()
            .min_h_0()
            .pt(dp(4.))
            .child(list)
            .scrollbar(&self.scroll, ScrollbarAxis::Both);
        v_flex()
            .size_full()
            .child(header)
            .children(self.error.clone().map(|error| error_bar(error, cx)))
            .child(tree)
            .children(more)
    }
}
