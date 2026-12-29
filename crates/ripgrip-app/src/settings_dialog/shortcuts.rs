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
    settings_dialog::{Card, SettingsDialog, row},
    theme::{dp, palette},
    widgets::{help, icon_button, small_text},
};

/// The next key press is for the key at this place of a command. The one after the last is a new one.
pub(super) struct Waiting {
    id: &'static str,
    place: usize,
    /// Gets the key before any shortcut does.
    _keys: Subscription,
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

    fn wait_for_key(&mut self, id: &'static str, place: usize, window: &Window, cx: &mut Context<Self>) {
        let (form, window) = (cx.weak_entity(), window.window_handle());
        let keys = cx.intercept_keystrokes(move |event, pressed_in, cx| {
            if pressed_in.window_handle() != window {
                return;
            }
            let pressed = event.keystroke.clone();
            if form.update(cx, |form, cx| form.take_key(id, place, &pressed, cx)).is_ok() {
                cx.stop_propagation();
            }
        });
        self.waiting = Some(Waiting { id, place, _keys: keys });
        cx.notify();
    }

    fn take_key(&mut self, id: &'static str, place: usize, pressed: &Keystroke, cx: &mut Context<Self>) {
        match keys::to_shortcut(pressed, cx) {
            Some(key) => self.set_key(id, place, Some(key), cx),
            None if pressed.key == "escape" => {}
            None if matches!(&*pressed.key, "backspace" | "delete") => self.set_key(id, place, None, cx),
            // Goes on waiting for a key that can be a shortcut.
            _ => return,
        }
        self.waiting = None;
        cx.notify();
    }

    fn is_waiting_for(&self, id: &str, place: usize) -> bool {
        self.waiting.as_ref().is_some_and(|waiting| waiting.id == id && waiting.place == place)
    }

    /// The commands that `fits` wants, with their keys. It gets the keys as a person reads them.
    pub(super) fn shortcuts(&self, fits: &dyn Fn(&Command, &[String]) -> bool, cx: &mut Context<Self>) -> Vec<Card> {
        let mut cards = Vec::new();
        for area in Area::ALL {
            let commands = keys::commands(cx).iter().filter(|command| command.area == area);
            let commands = commands.filter(|command| {
                let keys = keys::keys_of(command, settings(cx), cx);
                fits(command, &keys.iter().map(|key| keys::label(key, cx)).collect::<Vec<_>>())
            });
            let rows: Vec<_> = commands.map(|command| self.shortcut(command, cx)).collect();
            if !rows.is_empty() {
                let help = cards.is_empty().then(|| {
                    let hint = tr!("Click a shortcut and press the new key. Backspace removes it, Escape keeps it.");
                    help(hint, cx).into_any_element()
                });
                cards.push(Card { title: area.title(), help, rows });
            }
        }
        cards
    }

    fn shortcut(&self, command: &Command, cx: &Context<Self>) -> AnyElement {
        let (colors, settings, id) = (palette(cx), settings(cx), command.id);
        let keys = keys::keys_of(command, settings, cx);
        let rivals = keys.iter().filter_map(|key| keys::rival(command, key, settings, cx));
        let rivals = rivals
            .map(|other| small_text(tr!("Also {command}", command = other.name()), colors.warning))
            .collect::<Vec<_>>();

        let wait = |place| cx.listener(move |form, _, window, cx| form.wait_for_key(id, place, window, cx));
        let button = |place: usize, text: String| {
            let is_waiting = self.is_waiting_for(id, place);
            let text = if is_waiting { tr!("Press a key…").into() } else { text };
            let name = tr!("Shortcut of {command}: {key}", command = command.name(), key = text);
            let button = Button::new((id, place)).label(text).accessibility_label(name);
            button.when(is_waiting, |button| button.primary()).on_click(wait(place))
        };
        let mut buttons: Vec<_> =
            keys.iter().enumerate().map(|(place, key)| button(place, keys::label(key, cx))).collect();
        let is_adding = self.is_waiting_for(id, keys.len());
        if keys.is_empty() || is_adding {
            let button = button(keys.len(), tr!("None").into());
            buttons.push(if is_adding { button } else { button.ghost().text_color(colors.text_faint) });
        }
        let add = icon_button(IconName::Plus, tr!("Add a Shortcut"), !is_adding, cx).on_click(wait(keys.len()));
        let reset = icon_button(IconName::Undo2, tr!("Use the Usual Shortcut"), true, cx).on_click(
            cx.listener(move |form, _, _, cx| form.change(|settings| drop(settings.shortcuts.remove(id)), cx)),
        );
        let is_changed = settings.shortcuts.contains_key(id);
        row(id, command.name())
            .children(rivals)
            .children(is_changed.then_some(reset))
            .children(buttons)
            .child(div().w(dp(26.)).flex_none().when(!keys.is_empty(), |place| place.child(add)))
            .into_any_element()
    }
}
