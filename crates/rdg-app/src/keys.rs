//! Keyboard shortcuts.

use std::rc::Rc;

use gpui_kit::{Action, App, KeyBinding, KeyBindingContextPredicate};

/// Makes `key` run `action` while the focus is inside `context`.
///
/// In `key`, `secondary` stands for Cmd on macOS and Ctrl elsewhere. The usual
/// `KeyBinding::new` cannot translate that. A later call wins over an earlier one for
/// the same key and context.
pub fn bind(key: &str, action: impl Action, context: Option<&str>, cx: &mut App) {
    let context = context.map(|text| Rc::new(KeyBindingContextPredicate::parse(text).expect("a valid context")));
    let binding = KeyBinding::load(key, Box::new(action), context, false, None, cx).expect("a valid key");
    cx.bind_keys([binding]);
}
