//! The keys of the commands.

use gpui_kit::{
    AnyElement, Context, Keystroke, Subscription, Window,
    assets::IconName,
    component::button::{Button, ButtonVariants as _},
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::Keys;

use crate::{
    keys::{self, Area, Command},
    language::tr,
    settings::settings,
    settings_dialog::{SettingsDialog, heading, row},
    theme::{dp, palette},
    widgets::{help, icon_button, small_text},
};

/// The next key press is for this.
pub(super) struct Waiting {
    target: Target,
    /// Gets the key before any shortcut does.
    _keys: Subscription,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    /// The key at this place of a command. The one after the last is a new one.
    Key(&'static str, usize),
    /// Finds the commands with this key.
    Search,
}

impl SettingsDialog {
    /// Replaces a key of a command, or takes it away.
    fn set_key(&mut self, id: &'static str, place: usize, key: Option<String>, cx: &mut Context<Self>) {
        let Some(command) = keys::commands(cx).iter().find(|command| command.id == id) else { return };
        let mut keys = keys::keys_of(command, settings(cx), cx);
        if place < keys.len() {
            keys.remove(place);
        }
        if let Some(key) = key.filter(|key| !keys.contains(key)) {
            keys.insert(place, key);
        }
        self.change(|settings| drop(settings.shortcuts.insert(id.to_owned(), Keys(keys))), cx);
    }

    fn wait_for_key(&mut self, target: Target, window: &Window, cx: &mut Context<Self>) {
        let (form, window) = (cx.weak_entity(), window.window_handle());
        let keys = cx.intercept_keystrokes(move |event, pressed_in, cx| {
            if pressed_in.window_handle() != window {
                return;
            }
            let pressed = event.keystroke.clone();
            if form.update(cx, |form, cx| form.take_key(target, &pressed, pressed_in, cx)).is_ok() {
                cx.stop_propagation();
            }
        });
        self.waiting = Some(Waiting { target, _keys: keys });
        cx.notify();
    }

    fn take_key(&mut self, target: Target, pressed: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        match (target, keys::to_shortcut(pressed, cx)) {
            (_, None) if pressed.key == "escape" => {}
            (Target::Key(id, place), Some(key)) => self.set_key(id, place, Some(key), cx),
            (Target::Key(id, place), None) if matches!(&*pressed.key, "backspace" | "delete") => {
                self.set_key(id, place, None, cx);
            }
            (Target::Search, Some(key)) => {
                let label = keys::label(&key, cx);
                self.search.update(cx, |search, cx| search.set_value(label.clone(), window, cx));
                self.found_key = Some(label);
            }
            // Goes on waiting for a key that can be a shortcut.
            _ => return,
        }
        self.waiting = None;
        cx.notify();
    }

    fn is_waiting_for(&self, target: Target) -> bool {
        self.waiting.as_ref().is_some_and(|waiting| waiting.target == target)
    }

    pub(super) fn key_search_button(&self, cx: &mut Context<Self>) -> Button {
        let is_waiting = self.is_waiting_for(Target::Search);
        let wait = cx.listener(|form, _, window, cx| form.wait_for_key(Target::Search, window, cx));
        let button = Button::new("key-search").icon(IconName::Keyboard).tooltip(tr!("Find by Shortcut"));
        button
            .accessibility_label(tr!("Find by Shortcut"))
            .when(is_waiting, |button| button.label(tr!("Press a key…")).primary())
            .on_click(wait)
    }

    /// The commands that `fits` wants, with their keys. It gets the keys as a person reads them.
    pub(super) fn shortcuts(
        &self,
        fits: &dyn Fn(&Command, &[String]) -> bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut lines = Vec::new();
        for area in Area::ALL {
            let commands = keys::commands(cx).iter().filter(|command| command.area == area);
            let commands = commands.filter(|command| {
                let keys = keys::keys_of(command, settings(cx), cx);
                fits(command, &keys.iter().map(|key| keys::label(key, cx)).collect::<Vec<_>>())
            });
            let commands: Vec<_> = commands.map(|command| self.shortcut(command, cx)).collect();
            if !commands.is_empty() {
                let hint = lines.is_empty().then(|| {
                    let hint = tr!("Click a shortcut and press the new key. Backspace removes it, Escape keeps it.");
                    help(hint, cx).into_any_element()
                });
                lines.push(heading(area.title(), hint));
                lines.extend(commands);
            }
        }
        lines
    }

    fn shortcut(&self, command: &Command, cx: &Context<Self>) -> AnyElement {
        let (colors, settings, id) = (palette(cx), settings(cx), command.id);
        let keys = keys::keys_of(command, settings, cx);
        let rivals = keys.iter().filter_map(|key| keys::rival(command, key, settings, cx));
        let rivals = rivals
            .map(|other| small_text(tr!("Also {command}", command = other.name()), colors.warning))
            .collect::<Vec<_>>();

        let wait =
            |place| cx.listener(move |form, _, window, cx| form.wait_for_key(Target::Key(id, place), window, cx));
        let button = |place: usize, text: String| {
            let is_waiting = self.is_waiting_for(Target::Key(id, place));
            let text = if is_waiting { tr!("Press a key…").into() } else { text };
            let name = tr!("Shortcut of {command}: {key}", command = command.name(), key = text);
            let button = Button::new((id, place)).label(text).accessibility_label(name);
            button.when(is_waiting, |button| button.primary()).on_click(wait(place))
        };
        let mut buttons: Vec<_> =
            keys.iter().enumerate().map(|(place, key)| button(place, keys::label(key, cx))).collect();
        let is_adding = self.is_waiting_for(Target::Key(id, keys.len()));
        if keys.is_empty() || is_adding {
            buttons.push(button(keys.len(), tr!("None").into()));
        }
        let add = icon_button(IconName::Plus, tr!("Add a Shortcut"), !keys.is_empty() && !is_adding, cx);
        let reset = icon_button(IconName::Undo2, tr!("Use the Usual Shortcut"), true, cx).on_click(
            cx.listener(move |form, _, _, cx| form.change(|settings| drop(settings.shortcuts.remove(id)), cx)),
        );
        let is_changed = settings.shortcuts.contains_key(id);
        row(command.name())
            .children(rivals)
            .children(buttons)
            .child(div().id((id, 100_usize)).flex_none().child(add.on_click(wait(keys.len()))))
            .child(div().id(id).w(dp(26.)).flex_none().when(is_changed, |place| place.child(reset)))
            .into_any_element()
    }
}
