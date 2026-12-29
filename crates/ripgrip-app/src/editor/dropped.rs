//! Takes the names of tables and columns that the user drags here from the explorer.

use gpui_kit::{Context, DragMoveEvent, Focusable as _, IntoElement, Window, canvas, fill, prelude::*, px, size};

use super::SqlEditor;
use crate::{explorer::DraggedNames, theme::palette};

impl SqlEditor {
    /// Remembers where the names would go, as long as the pointer is over the text.
    pub(super) fn on_names_over(
        &mut self,
        event: &DragMoveEvent<DraggedNames>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = event.event.position;
        let is_here = !self.read_only && event.bounds.contains(&position);
        let place = is_here.then(|| self.state.read(cx).index_for_mouse_position(position).0);
        if self.drop_at != place {
            self.drop_at = place;
            cx.notify();
        }
    }

    pub(super) fn on_names_dropped(&mut self, names: &DraggedNames, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.drop_at.take() else { return };
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let text = self.text(cx);
        let mut names = names.list_for(self.language.source.get(), self.language.schema.borrow().as_deref(), cx);
        if text[..at].ends_with(is_word) {
            names.insert(0, ' ');
        }
        if text[at..].starts_with(is_word) {
            names.push(' ');
        }
        self.set_caret(at, cx);
        self.insert(&names, window, cx);
        self.focus_handle(cx).focus(window, cx);
    }

    /// A line at the place where the names would go.
    pub(super) fn drop_mark(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        // The user can also give up while the pointer is here.
        let at = self.drop_at.filter(|_| cx.has_active_drag())?;
        let (state, color) = (self.state.clone(), palette(cx).accent);
        let paint = move |_, (), window: &mut Window, cx: &mut gpui_kit::App| {
            if let Some(mut place) = state.read(cx).range_to_bounds(&(at..at)) {
                place.size = size(px(2.), place.size.height);
                window.paint_quad(fill(place, color));
            }
        };
        Some(canvas(|_, _, _| (), paint).absolute().inset_0())
    }
}
