//! Shows the letter that Vim is on. The library has only a thin caret, which stays in front of it.

use std::ops::Range;

use gpui_kit::{
    App, Bounds, ContentMask, Context, Focusable as _, InputHandler, IntoElement, Pixels, UTF16Selection, WeakEntity,
    Window, canvas, component::input::EditorState, fill, point, prelude::*, px, size,
};
use ripgrip_sql::vim::Mode;

use crate::editor::{SqlEditor, frame::text_area};
use crate::theme::palette;

/// Where a letter is. The end of a line has none, but the caret can be there.
fn letter_bounds(state: &EditorState, offset: usize) -> Option<Bounds<Pixels>> {
    let (height, text) = (state.line_height()?, state.text());
    // Vim hears of a change by others only after this could have been painted.
    let offset = text.floor_char_boundary(offset.min(text.len()));
    let letter = text.slice(offset..text.len()).chars().next().filter(|letter| !matches!(letter, '\r' | '\n'));
    let place = state.range_to_bounds(&(offset..offset + letter.map_or(0, char::len_utf8)))?;
    let width = if place.size.width > px(1.) { place.size.width } else { height * 0.4 };
    Some(Bounds::new(place.origin, size(width, height)))
}

impl SqlEditor {
    pub(in crate::editor) fn vim_block(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let mode = self.vim()?.mode();
        if mode == Mode::Insert {
            return None;
        }
        let (state, focus, editor) = (self.state.clone(), self.focus_handle(cx), cx.weak_entity());
        let (caret, color) = (self.vim_caret(), palette(cx).text.opacity(0.35));
        let paint = move |area, (), window: &mut Window, cx: &mut App| {
            if !focus.is_focused(window) {
                return;
            }
            if !mode.is_typing() {
                // The last one gets the text.
                window.handle_input(&focus, NoText(editor), cx);
            }
            let state = state.read(cx);
            let place = letter_bounds(state, caret.unwrap_or(state.cursor()));
            let Some((mut place, bounds)) = place.zip(text_area(state, area)) else { return };
            if mode == Mode::Replace {
                let height = px(2.);
                place = Bounds::new(point(place.left(), place.bottom() - height), size(place.size.width, height));
            }
            window.with_content_mask(Some(ContentMask { bounds }), |window| window.paint_quad(fill(place, color)));
        };
        Some(canvas(|_, _, _| (), paint).absolute().inset_0())
    }
}

/// Tells the system that nobody writes here, so that it does not put letters together into a syllable.
struct NoText(WeakEntity<SqlEditor>);

impl InputHandler for NoText {
    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut App) -> Option<UTF16Selection> {
        None
    }

    fn marked_text_range(&mut self, _: &mut Window, _: &mut App) -> Option<Range<usize>> {
        None
    }

    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<String> {
        None
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut App) {
        // The user has just gone to the insert mode, and is faster than the next frame.
        let _ = self.0.update(cx, |editor, cx| {
            if editor.vim_caret().is_none() {
                editor.insert(text, window, cx);
            }
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut App) {}

    fn bounds_for_range(&mut self, _: Range<usize>, _: &mut Window, _: &mut App) -> Option<Bounds<Pixels>> {
        None
    }

    fn character_index_for_point(&mut self, _: gpui_kit::Point<Pixels>, _: &mut Window, _: &mut App) -> Option<usize> {
        None
    }

    fn accepts_text_input(&mut self, _: &mut Window, _: &mut App) -> bool {
        false
    }
}
