//! Keyboard shortcuts.
//!
//! Keys such as the arrows always do the same, and every panel binds its own with [`bind`].
//! The user can choose the keys of the [`Command`]s. They are bound again after each change.

mod presets;

use std::rc::Rc;

use crate::language::{self, tr};
use gpui_kit::{Action, App, Global, KeyBinding, KeyBindingContextPredicate, Keystroke, component::kbd::Kbd};
use ripgrip_db::Settings;

use self::presets::preset;

/// Makes `key` run `action` while the focus is inside `context`.
///
/// In `key`, `secondary` stands for Cmd on macOS and Ctrl elsewhere. The usual
/// `KeyBinding::new` cannot translate that. A later call wins over an earlier one for
/// the same key and context.
pub fn bind(key: &str, action: impl Action, context: Option<&str>, cx: &mut App) {
    let binding = binding(key, Box::new(action), context, cx).expect("a valid key");
    cx.bind_keys([binding]);
}

/// In these, one thing is chosen from a list: those that drop down, menus, and those below a field.
const LISTS: [&str; 8] = [
    "List",
    "PopupMenu",
    "SourceList",
    "UsedFilters",
    "RunChoices",
    "SearchList > Input",
    "ExplorerFind > Input",
    "SqlEditor > Input",
];

/// Ctrl+P and Ctrl+N do in every list what the arrow keys do. That keeps the hands on the letters.
fn list_keys(bound: &[KeyBinding], cx: &App) -> Vec<KeyBinding> {
    let lists = LISTS.map(|list| KeyBindingContextPredicate::parse(list).expect("a valid context"));
    let find = |arrow: &str, key: &str| -> Vec<KeyBinding> {
        let arrow = parse(arrow, cx);
        let is_arrow = |binding: &&KeyBinding| match binding.keystrokes() {
            [pressed] => Some(pressed.inner()) == arrow.as_ref(),
            _ => false,
        };
        let is_in_list = |binding: &&KeyBinding| binding.predicate().is_some_and(|context| lists.contains(&context));
        let arrows = bound.iter().filter(is_arrow).filter(is_in_list);
        let same = |binding: &KeyBinding| {
            KeyBinding::load(key, binding.action().boxed_clone(), binding.predicate(), false, None, cx).ok()
        };
        arrows.filter_map(same).collect()
    };
    [find("up", "ctrl-p"), find("down", "ctrl-n")].concat()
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
            Area::Window => tr!("Everywhere"),
            Area::Explorer => tr!("Database Explorer"),
            Area::Editor => tr!("SQL Editor"),
            Area::Grid => tr!("Data"),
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
    /// In English. [`Self::name`] is what the user sees.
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

    pub fn name(&self) -> &'static str {
        language::text(self.label)
    }

    pub fn action(&self) -> &dyn Action {
        &*self.action
    }
}

/// Everything that the app can bind to keys.
struct Keys {
    commands: Vec<Command>,
    /// All that was bound before the commands.
    fixed: Vec<KeyBinding>,
    /// These come first in a list, even if a command has the same key.
    in_lists: Vec<KeyBinding>,
}

impl Global for Keys {}

/// Has to come after every call of [`bind`].
pub fn install(commands: Vec<Command>, cx: &mut App) {
    let fixed: Vec<KeyBinding> = cx.key_bindings().borrow().bindings().cloned().collect();
    let in_lists = list_keys(&fixed, cx);
    cx.set_global(Keys { commands, fixed, in_lists });
}

pub fn commands(cx: &App) -> &[Command] {
    &cx.global::<Keys>().commands
}

/// Gives the commands their keys.
pub fn apply(settings: &Settings, cx: &mut App) {
    let keys = cx.global::<Keys>();
    let mut bindings = keys.fixed.clone();
    for command in &keys.commands {
        for key in keys_of(command, settings, cx) {
            let contexts = command.area.contexts().iter();
            bindings
                .extend(contexts.filter_map(|context| binding(&key, command.action.boxed_clone(), Some(context), cx)));
        }
    }
    bindings.extend(keys.in_lists.iter().cloned());
    cx.clear_key_bindings();
    cx.bind_keys(bindings);
}

/// The keys of a command, as they are in the settings: those that the user has chosen, or else
/// those of the keymap, or else the usual one.
pub fn keys_of(command: &Command, settings: &Settings, cx: &App) -> Vec<String> {
    if let Some(chosen) = settings.shortcuts.get(command.id) {
        // Someone may have edited the file by hand.
        return chosen.0.iter().filter(|key| parse(key, cx).is_some()).cloned().collect();
    }
    let preset = preset(settings.keymap);
    if let Some((_, keys)) = preset.iter().find(|(id, _)| *id == command.id) {
        return keys.iter().map(|key| key.to_string()).collect();
    }
    // The keymap can need the key for something else.
    let is_free = |key: &&str| {
        let key = parse(key, cx);
        let rivals = commands(cx).iter().filter(|other| other.area.overlaps(command.area));
        let keys = rivals.filter_map(|other| preset.iter().find(|(id, _)| *id == other.id));
        !keys.flat_map(|(_, keys)| *keys).any(|other| parse(other, cx) == key)
    };
    command.default.filter(is_free).map(str::to_owned).into_iter().collect()
}

pub fn parse(key: &str, cx: &App) -> Option<Keystroke> {
    Keystroke::parse_with_os(key, cx.platform_info().os).ok()
}

/// A key as a person reads it.
pub fn label(key: &str, cx: &App) -> String {
    parse(key, cx).map(|key| Kbd::format(&key)).unwrap_or_default()
}

/// Another command that the same key stands for.
pub fn rival<'a>(command: &Command, key: &str, settings: &Settings, cx: &'a App) -> Option<&'a Command> {
    let key = parse(key, cx)?;
    let mut others = commands(cx).iter().filter(|other| other.id != command.id && other.area.overlaps(command.area));
    others.find(|other| keys_of(other, settings, cx).iter().any(|other| parse(other, cx).as_ref() == Some(&key)))
}

/// The pressed key for the settings. `None` if it is needed for typing or moving around.
pub fn to_shortcut(pressed: &Keystroke, cx: &App) -> Option<String> {
    let modifiers = pressed.modifiers;
    let is_function_key = pressed.key.strip_prefix('f').is_some_and(|number| number.parse::<u8>().is_ok());
    let fits = !pressed.is_modifier_key()
        && (is_function_key || modifiers.control || modifiers.alt || modifiers.platform || modifiers.function);
    fits.then(|| pressed.unparse(cx.platform_info().os))
}
