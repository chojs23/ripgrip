//! Keyboard shortcuts.
//!
//! Keys such as the arrows always do the same, and every panel binds its own with [`bind`].
//! The user can choose the keys of the [`Command`]s. They are bound again after each change.

use std::{collections::BTreeMap, rc::Rc};

use gpui_kit::{Action, App, Global, KeyBinding, KeyBindingContextPredicate, Keystroke, component::kbd::Kbd};

/// Makes `key` run `action` while the focus is inside `context`.
///
/// In `key`, `secondary` stands for Cmd on macOS and Ctrl elsewhere. The usual
/// `KeyBinding::new` cannot translate that. A later call wins over an earlier one for
/// the same key and context.
pub fn bind(key: &str, action: impl Action, context: Option<&str>, cx: &mut App) {
    let binding = binding(key, Box::new(action), context, cx).expect("a valid key");
    cx.bind_keys([binding]);
}

/// `None` if there is no such key.
fn binding(key: &str, action: Box<dyn Action>, context: Option<&str>, cx: &App) -> Option<KeyBinding> {
    let context = context.map(|text| Rc::new(KeyBindingContextPredicate::parse(text).expect("a valid context")));
    KeyBinding::load(key, action, context, false, None, cx).ok()
}

/// Where a command works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Window,
    Explorer,
    Editor,
    Grid,
}

impl Area {
    pub const ALL: [Area; 4] = [Area::Window, Area::Explorer, Area::Editor, Area::Grid];

    pub fn title(self) -> &'static str {
        match self {
            Area::Window => "Everywhere",
            Area::Explorer => "Database Explorer",
            Area::Editor => "SQL Editor",
            Area::Grid => "Data",
        }
    }

    fn contexts(self) -> &'static [&'static str] {
        match self {
            // Text fields have their own use for some keys, and they would come first.
            Area::Window => &["MainWindow", "MainWindow > Input"],
            Area::Explorer => &["Explorer"],
            Area::Editor => &["SqlEditor > Input"],
            Area::Grid => &["Grid"],
        }
    }

    /// Whether one key cannot stand for a command here and for one there.
    fn overlaps(self, other: Area) -> bool {
        self == other || self == Area::Window || other == Area::Window
    }
}

/// Something with a key that the user can change.
pub struct Command {
    /// Stands for the command in the settings file, so it must stay the same.
    pub id: &'static str,
    pub label: &'static str,
    pub area: Area,
    default: Option<&'static str>,
    action: Box<dyn Action>,
}

impl Command {
    /// Without a default key, it is up to the user to give it one.
    pub fn new(
        area: Area,
        id: &'static str,
        label: &'static str,
        default: impl Into<Option<&'static str>>,
        action: impl Action,
    ) -> Self {
        Self { id, label, area, default: default.into(), action: Box::new(action) }
    }

    pub fn action(&self) -> &dyn Action {
        &*self.action
    }
}

pub type Shortcuts = BTreeMap<String, Option<String>>;

/// Everything that the app can bind to keys.
struct Keys {
    commands: Vec<Command>,
    /// All that was bound before the commands.
    fixed: Vec<KeyBinding>,
}

impl Global for Keys {}

/// Has to come after every call of [`bind`].
pub fn install(commands: Vec<Command>, cx: &mut App) {
    let fixed = cx.key_bindings().borrow().bindings().cloned().collect();
    cx.set_global(Keys { commands, fixed });
}

pub fn commands(cx: &App) -> &[Command] {
    &cx.global::<Keys>().commands
}

/// Gives the commands the keys that the user has chosen, or else their usual ones.
pub fn apply(shortcuts: &Shortcuts, cx: &mut App) {
    let keys = cx.global::<Keys>();
    let mut bindings = keys.fixed.clone();
    for command in &keys.commands {
        for context in command.area.contexts() {
            let bind = |key: &str| binding(key, command.action.boxed_clone(), Some(context), cx);
            bindings.extend(key_of(command, shortcuts, cx).as_deref().and_then(bind));
        }
    }
    cx.clear_key_bindings();
    cx.bind_keys(bindings);
}

/// The key of a command, as it is in the settings.
fn key_of(command: &Command, shortcuts: &Shortcuts, cx: &App) -> Option<String> {
    let chosen = match shortcuts.get(command.id) {
        Some(None) => return None,
        Some(Some(key)) => parse(key, cx).map(|_| key.clone()),
        None => None,
    };
    chosen.or_else(|| command.default.map(str::to_owned))
}

fn parse(key: &str, cx: &App) -> Option<Keystroke> {
    Keystroke::parse_with_os(key, cx.platform_info().os).ok()
}

/// The key of a command, as a person reads it.
pub fn label_of(command: &Command, shortcuts: &Shortcuts, cx: &App) -> Option<String> {
    key_of(command, shortcuts, cx).and_then(|key| parse(&key, cx)).map(|key| Kbd::format(&key))
}

/// Another command that the same key stands for.
pub fn rival<'a>(command: &Command, shortcuts: &Shortcuts, cx: &'a App) -> Option<&'a Command> {
    let key = |command: &Command| key_of(command, shortcuts, cx).and_then(|key| parse(&key, cx));
    let own = key(command)?;
    let mut others = commands(cx).iter().filter(|other| other.id != command.id && other.area.overlaps(command.area));
    others.find(|other| key(other).as_ref() == Some(&own))
}

/// The pressed key for the settings. `None` if it is needed for typing or moving around.
pub fn to_shortcut(pressed: &Keystroke, cx: &App) -> Option<String> {
    let modifiers = pressed.modifiers;
    let is_function_key = pressed.key.strip_prefix('f').is_some_and(|number| number.parse::<u8>().is_ok());
    let fits = !pressed.is_modifier_key()
        && (is_function_key || modifiers.control || modifiers.alt || modifiers.platform || modifiers.function);
    fits.then(|| pressed.unparse(cx.platform_info().os))
}
