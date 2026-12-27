//! Remembers what was copied in this app, to paste it again later.
//!
//! What other apps copy is not in it. The app would have to read the clipboard without being asked,
//! which can hold a password, and about which macOS warns the user.

use std::collections::VecDeque;

use gpui_kit::{App, ClipboardEntry, ClipboardItem, Global, Window, component::input::Paste};

use crate::{
    grid::{Block, read_block, write_block},
    language::{counted, tr},
    pick_dialog::{PickRow, one_line, pick},
};

const MOST: usize = 50;
/// All texts together have at most this many bytes. The last one is kept, however long it is.
const BYTES: usize = 10_000_000;

/// The last one comes first.
#[derive(Default)]
struct Clips(VecDeque<String>);

impl Global for Clips {}

/// Puts a text on the clipboard.
pub fn copy(text: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
    remember(text, cx);
}

/// The cells that the app has copied last, with the text that stands for them. The text alone does not
/// tell a NULL from an empty cell, nor a line break in a cell from the next row.
struct Cells(String, Block);

impl Global for Cells {}

/// Puts cells on the clipboard.
pub fn copy_block(block: Block, cx: &mut App) {
    let text = write_block(&block);
    cx.set_global(Cells(text.clone(), block));
    copy(text, cx);
}

/// The cells on the clipboard, wherever they come from.
pub fn block(cx: &App) -> Block {
    let item = cx.read_from_clipboard();
    // An empty text, as of a single NULL, comes back as no text.
    let is_text = |entry: &ClipboardEntry| matches!(entry, ClipboardEntry::String(_));
    let has_others = item.as_ref().is_some_and(|item| !item.entries().iter().all(is_text));
    let text = item.and_then(|item| item.text()).unwrap_or_default();
    if text.is_empty() && has_others {
        return Block::new();
    }
    match cx.try_global::<Cells>() {
        Some(Cells(copied, block)) if *copied == text => block.clone(),
        _ => read_block(&text),
    }
}

/// Remembers what the clipboard holds. Only for when this app has just put it there.
pub fn remember_clipboard(cx: &mut App) {
    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
        remember(text, cx);
    }
}

fn remember(text: String, cx: &mut App) {
    if text.is_empty() {
        return;
    }
    let clips = &mut cx.default_global::<Clips>().0;
    clips.retain(|clip| *clip != text);
    clips.push_front(text);
    let mut bytes = 0;
    let fitting = clips.iter().take_while(|clip| {
        bytes += clip.len();
        bytes <= BYTES
    });
    let fitting = fitting.count().clamp(1, MOST);
    clips.truncate(fitting);
}

/// Lets the user pick one of the texts, and pastes it to where the focus is.
pub fn paste_earlier(window: &mut Window, cx: &mut App) {
    let texts: Vec<String> = cx.default_global::<Clips>().0.iter().cloned().collect();
    let row = |text: &String| {
        let lines = text.lines().count();
        let note = if lines > 1 { counted(lines, "line") } else { String::new() };
        PickRow { title: one_line(text), note: note.into() }
    };
    let rows = texts.iter().map(row).collect();
    let focus = window.focused(cx);
    let (title, hint) = (tr!("Paste from History"), tr!("Words of the text"));
    pick(title, hint, rows, 0, window, cx, move |index, window, cx| {
        copy(texts[index].clone(), cx);
        if let Some(focus) = &focus {
            focus.focus(window, cx);
        }
        window.dispatch_action(Box::new(Paste), cx);
    });
}
