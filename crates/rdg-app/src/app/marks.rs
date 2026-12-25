//! Puts bookmarks on what is open, and goes from one to the next.

use gpui_kit::{Context, EntityId, Window};
use rdg_db::{Bookmark, Panel, SavedTab};

use crate::{
    action::Status,
    app::{
        MainWindow,
        bookmarks::Bookmarks,
        commands::{NextBookmark, PreviousBookmark, ShowBookmarks, ToggleBookmark},
        tab::Tab,
    },
    language::tr,
};

impl MainWindow {
    /// The place that the user is at.
    fn bookmark_here(&self, cx: &Context<Self>) -> Option<Bookmark> {
        let tab = self.tabs.active()?;
        let line = match tab {
            Tab::Console(view) => Some(view.read(cx).editor.read(cx).line_at_caret(cx)),
            _ => None,
        };
        let tab = SavedTab { pinned: false, preview: false, ..tab.saved(cx)? };
        Some(Bookmark { tab, line, note: String::new() })
    }

    pub(super) fn on_toggle_bookmark(&mut self, _: &ToggleBookmark, _: &mut Window, cx: &mut Context<Self>) {
        let Some(here) = self.bookmark_here(cx) else { return };
        let (is_new, has_line) = (!Bookmarks::all(cx).iter().any(|other| other.is_at(&here)), here.line.is_some());
        let changed = Bookmarks::change(cx, |list| match is_new {
            true => list.push(here),
            false => list.retain(|other| !other.is_at(&here)),
        });
        match changed {
            // A line shows by itself whether it has one.
            Ok(()) if has_line => {}
            Ok(()) => {
                let text = if is_new { tr!("Bookmark added") } else { tr!("Bookmark removed") };
                self.say(Status { text: text.to_owned(), is_error: false }, cx);
            }
            Err(error) => self.show(Err(error), cx),
        }
    }

    pub(super) fn on_show_bookmarks(&mut self, _: &ShowBookmarks, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_panel(Panel::Bookmarks, window, cx);
    }

    pub(super) fn on_next_bookmark(&mut self, _: &NextBookmark, window: &mut Window, cx: &mut Context<Self>) {
        self.step_bookmark(true, window, cx);
    }

    pub(super) fn on_previous_bookmark(&mut self, _: &PreviousBookmark, window: &mut Window, cx: &mut Context<Self>) {
        self.step_bookmark(false, window, cx);
    }

    /// First goes through those of the tab, and then on to the next tab that has some.
    fn step_bookmark(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let list = Bookmarks::all(cx);
        let Some(last) = list.len().checked_sub(1) else { return };
        let here = self.bookmark_here(cx);
        let line = |bookmark: &Bookmark| bookmark.line.as_ref().map(|line| line.number);
        let own = |bookmark: &&Bookmark| here.as_ref().is_some_and(|here| bookmark.tab.is_same_as(&here.tab));
        let here_line = here.as_ref().and_then(line);
        let next = match (list.iter().position(|b| own(&b)), forward) {
            (None, true) => 0,
            (None, false) => last,
            (Some(first), true) => {
                let passed = list[first..].iter().take_while(|b| own(b) && line(b) <= here_line).count();
                (first + passed) % list.len()
            }
            (Some(first), false) => {
                let before = list[first..].iter().take_while(|b| own(b) && line(b) < here_line).count();
                (first + before).checked_sub(1).unwrap_or(last)
            }
        };
        self.go_to_bookmark(&list[next].clone(), window, cx);
    }

    pub(super) fn go_to_bookmark(&mut self, bookmark: &Bookmark, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = bookmark.clone();
        if self.find_open(&bookmark.tab, cx).is_none()
            && self.leave_to_other(&bookmark.tab, cx, move |app, window, cx| app.go_to_bookmark(&wanted, window, cx))
        {
            return;
        }
        self.open(bookmark.tab.clone(), window, cx);
        // It is not there if it could not be opened.
        let open = self.tabs.active().filter(|tab| tab.saved(cx).is_some_and(|open| open.is_same_as(&bookmark.tab)));
        if let (Some(Tab::Console(tab)), Some(line)) = (open, &bookmark.line) {
            tab.read(cx).editor.clone().update(cx, |editor, cx| editor.go_to_line(line, cx));
        }
    }

    /// Shows the marks in the texts that are open.
    pub(super) fn mark_lines(&self, cx: &mut Context<Self>) {
        self.tabs.iter().for_each(|tab| Self::mark_lines_in(tab, cx));
    }

    pub(super) fn mark_lines_in(tab: &Tab, cx: &mut Context<Self>) {
        if let (Tab::Console(view), Some(saved)) = (tab, tab.saved(cx)) {
            let lines = Bookmarks::lines_of(&saved, cx);
            view.read(cx).editor.clone().update(cx, |editor, cx| editor.mark_lines(&lines, cx));
        }
    }

    /// Remembers where the marked lines are after an edit.
    pub(super) fn follow_lines(&self, tab: EntityId, cx: &mut Context<Self>) {
        let tab = self.tabs.iter().find(|open| open.id() == tab);
        if let Some((Tab::Console(view), Some(saved))) = tab.map(|tab| (tab, tab.saved(cx))) {
            let lines = view.read(cx).editor.read(cx).marked_lines(cx);
            if !lines.is_empty() {
                Bookmarks::moved(&saved, lines, cx);
            }
        }
    }

    /// Removes the bookmarks of what is gone for good.
    pub(super) fn drop_bookmarks(&mut self, is_gone: impl Fn(&SavedTab) -> bool, cx: &mut Context<Self>) {
        if Bookmarks::all(cx).iter().any(|bookmark| is_gone(&bookmark.tab)) {
            let changed = Bookmarks::change(cx, |list| list.retain(|bookmark| !is_gone(&bookmark.tab)));
            self.show(changed, cx);
        }
    }
}
