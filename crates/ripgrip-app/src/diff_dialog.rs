//! Compares the text of an editor with another one, or with its own earlier versions, and takes
//! over from there what the user wants.

use std::{ops::Range, rc::Rc};

use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable as _, ScrollStrategy, SharedString, Subscription,
    UniformListScrollHandle, Window,
    component::{
        WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::*,
    uniform_list,
};
use ripgrip_db::{DbError, Store};
use ripgrip_sql::Edit;

use crate::{
    diff_view::{self, DiffView, Take},
    editor::SqlEditor,
    keys::bind,
    language::tr,
    search_list::{Key, search_row},
    theme::{SMALL_TEXT, TEXT, dp, palette},
    widgets::{dialog_button, dialog_footer, error_bar, plain},
};

const HEIGHT: f32 = 560.;

/// One of the texts to compare with.
pub struct Other {
    pub name: SharedString,
    /// Stands below the name in the list.
    pub note: SharedString,
    pub text: OtherText,
}

pub enum OtherText {
    Here(String),
    /// The id of a version in the store.
    Version(i64),
}

/// The text that the user works on.
pub struct Own {
    pub name: SharedString,
    pub editor: Entity<SqlEditor>,
    /// Only this part is compared, if there is one.
    pub part: Option<Range<usize>>,
}

/// Runs before the whole text is replaced.
pub type BeforeRestore = Rc<dyn Fn(&mut App)>;

pub struct DiffDialog {
    others: Vec<Other>,
    selected: usize,
    own: Own,
    store: Store,
    view: Entity<DiffView>,
    scroll: UniformListScrollHandle,
    error: Option<DbError>,
    _taken: Subscription,
}

pub fn bind_keys(cx: &mut App) {
    diff_view::bind_keys(cx);
    bind("up", Key::Previous, Some(diff_view::CONTEXT), cx);
    bind("down", Key::Next, Some(diff_view::CONTEXT), cx);
}

/// Shows two texts that nobody can change here.
pub fn compare_two(
    title: SharedString,
    names: [SharedString; 2],
    texts: [String; 2],
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| {
        let mut view = DiffView::new(names, cx);
        view.compare(texts, None, false, cx);
        view
    });
    let focus = view.focus_handle(cx);
    window.defer(cx, move |window, cx| focus.focus(window, cx));
    window.open_dialog(cx, move |shell, _, cx| {
        let content = div().h(dp(HEIGHT)).child(view.clone());
        plain(shell, dp(1160.), cx).title(title.clone()).child(content).footer(close_button())
    });
}

fn close_button() -> impl IntoElement {
    let close = Button::new("ok").label(tr!("Close")).primary();
    h_flex().justify_end().child(dialog_button(close, |window, cx| window.close_dialog(cx)))
}

impl DiffDialog {
    fn new(others: Vec<Other>, own: Own, store: Store, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let dialog = cx.new(|cx| {
            let view = cx.new(|cx| DiffView::new(Default::default(), cx));
            let taken = cx.subscribe_in(&view, window, |dialog: &mut Self, _, Take(edit), window, cx| {
                dialog.take(edit.range.clone(), &edit.text, window, cx);
                dialog.compare(true, cx);
            });
            let scroll = UniformListScrollHandle::new();
            let mut dialog = Self { others, selected: 0, own, store, view, scroll, error: None, _taken: taken };
            dialog.compare(false, cx);
            dialog
        });
        let focus = dialog.read(cx).view.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        dialog
    }

    /// Compares with one text.
    pub fn open(title: SharedString, other: Other, own: Own, store: Store, window: &mut Window, cx: &mut App) {
        let dialog = Self::new(vec![other], own, store, window, cx);
        window.open_dialog(cx, move |shell, _, cx| {
            plain(shell, dp(1160.), cx).title(title.clone()).child(dialog.clone()).footer(close_button())
        });
    }

    /// Compares with one of the versions, and can go back to it.
    pub fn open_versions(
        title: SharedString,
        versions: Vec<Other>,
        own: Own,
        store: Store,
        before: BeforeRestore,
        window: &mut Window,
        cx: &mut App,
    ) {
        let dialog = Self::new(versions, own, store, window, cx);
        window.open_dialog(cx, move |shell, _, cx| {
            let (restored, before) = (dialog.clone(), before.clone());
            let footer = dialog_footer(tr!("Restore"), true, move |window, cx| {
                let done = restored.update(cx, |dialog, cx| dialog.restore(&before, window, cx));
                if done {
                    window.close_dialog(cx);
                }
            });
            plain(shell, dp(1160.), cx).title(title.clone()).child(dialog.clone()).footer(footer)
        });
    }

    fn other_text(&self) -> ripgrip_db::Result<String> {
        match &self.others[self.selected].text {
            OtherText::Here(text) => Ok(text.clone()),
            OtherText::Version(id) => self.store.version_text(*id),
        }
    }

    fn own_text(&self, cx: &App) -> String {
        let text = self.own.editor.read(cx).text(cx);
        match &self.own.part {
            Some(part) => text[part.clone()].to_owned(),
            None => text,
        }
    }

    fn compare(&mut self, stays: bool, cx: &mut Context<Self>) {
        let (own, dialect) = (self.own_text(cx), self.own.editor.read(cx).dialect());
        let (other, error) = match self.other_text() {
            Ok(text) => (text, None),
            Err(error) => (own.clone(), Some(error)),
        };
        self.error = error;
        let names = [self.others[self.selected].name.clone(), self.own.name.clone()];
        let can_take = !self.own.editor.read(cx).is_read_only();
        self.view.update(cx, |view, cx| {
            view.can_take = can_take;
            view.set_names(names);
            view.compare([other, own], Some(dialect), stays, cx);
        });
        cx.notify();
    }

    /// Changes the editor, where Undo takes it back.
    fn take(&mut self, place: Range<usize>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let place = match &mut self.own.part {
            Some(part) => {
                part.end = part.end + text.len() - place.len();
                part.start + place.start..part.start + place.end
            }
            None => place,
        };
        self.own
            .editor
            .update(cx, |editor, cx| editor.change(Edit { range: place, text: text.to_owned() }, window, cx));
    }

    /// `false` if the version cannot be read.
    fn restore(&mut self, before: &BeforeRestore, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Ok(text) = self.other_text() else { return false };
        before(cx);
        let all = 0..self.own_text(cx).len();
        self.take(all, &text, window, cx);
        true
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        if index != self.selected {
            self.selected = index;
            self.compare(false, cx);
        }
    }

    fn on_key(&mut self, key: &Key, _: &mut Window, cx: &mut Context<Self>) {
        self.select(key.step(self.selected, self.others.len()), cx);
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Other { name, note, .. } = &self.others[index];
        let note = div().flex_none().text_size(SMALL_TEXT).text_color(palette(cx).text_muted).child(note.clone());
        search_row(index, name.clone(), index == self.selected, cx)
            .on_click(cx.listener(move |dialog, _, _, cx| dialog.select(index, cx)))
            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
            .child(note)
            .into_any_element()
    }
}

impl Render for DiffDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = cx.processor(|dialog, range: Range<usize>, _, cx| {
            range.map(|index| dialog.row(index, cx)).collect::<Vec<_>>()
        });
        let list = (self.others.len() > 1 || matches!(self.others[0].text, OtherText::Version(_))).then(|| {
            let list = uniform_list("versions", self.others.len(), rows).track_scroll(&self.scroll).size_full();
            div().w(dp(270.)).h_full().flex_none().child(list).vertical_scrollbar(&self.scroll)
        });
        let error = self.error.as_ref().map(|error| error_bar(error.message.clone(), cx));
        let view = v_flex().flex_1().min_w_0().h_full().children(error).child(self.view.clone());
        h_flex()
            .on_action(cx.listener(Self::on_key))
            .text_size(TEXT)
            .items_stretch()
            .h(dp(HEIGHT))
            .gap(dp(8.))
            .children(list)
            .child(view)
    }
}
