//! The keys of the commands.

use gpui_kit::{
    AnyElement, Context, Subscription,
    assets::IconName,
    component::button::{Button, ButtonVariants as _},
    div,
    prelude::{FluentBuilder as _, *},
    px,
};

use crate::{
    keys::{self, Area, Command},
    settings::settings,
    settings_dialog::{SettingsDialog, heading, row},
    theme::{SMALL_TEXT, palette},
    widgets::{icon_button, small_text},
};

pub(super) struct Waiting {
    command: &'static str,
    /// Gets the key before any shortcut does.
    _keys: Subscription,
}

impl SettingsDialog {
    fn set_shortcut(&mut self, command: &str, key: Option<String>, cx: &mut Context<Self>) {
        self.change(|settings| drop(settings.shortcuts.insert(command.to_owned(), key)), cx);
    }

    /// The next key press becomes the shortcut of the command.
    fn wait_for_key(&mut self, command: &'static str, cx: &mut Context<Self>) {
        let form = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, _, cx| {
            let pressed = event.keystroke.clone();
            let taken = form.update(cx, |form, cx| form.take_key(command, &pressed, cx));
            if taken.is_ok() {
                cx.stop_propagation();
            }
        });
        self.waiting = Some(Waiting { command, _keys: keys });
        cx.notify();
    }

    fn take_key(&mut self, command: &'static str, pressed: &gpui_kit::Keystroke, cx: &mut Context<Self>) {
        match (pressed.key.as_str(), keys::to_shortcut(pressed, cx)) {
            (_, Some(key)) => self.set_shortcut(command, Some(key), cx),
            ("backspace" | "delete", None) => self.set_shortcut(command, None, cx),
            ("escape", None) => {}
            // Goes on waiting for a key that can be a shortcut.
            _ => return,
        }
        self.waiting = None;
        cx.notify();
    }

    /// The commands that `fits` wants, with their keys. It gets the key as a person reads it.
    pub(super) fn shortcuts(&self, fits: &dyn Fn(&Command, &str) -> bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let shortcuts = &settings(cx).shortcuts;
        let mut lines = Vec::new();
        for area in Area::ALL {
            let commands = keys::commands(cx).iter().filter(|command| command.area == area);
            let commands = commands.filter(|command| {
                let key = keys::label_of(command, shortcuts, cx).unwrap_or_default();
                fits(command, &key)
            });
            let commands: Vec<_> = commands.map(|command| self.shortcut(command, cx)).collect();
            if !commands.is_empty() {
                lines.push(heading(area.title()));
                lines.extend(commands);
            }
        }
        if !lines.is_empty() {
            let hint = "Click a shortcut and press the new key. Backspace takes it away, and Escape keeps the old one.";
            let hint = div().px(px(8.)).pt(px(8.)).text_size(SMALL_TEXT).text_color(palette(cx).text_muted).child(hint);
            lines.insert(0, hint.into_any_element());
        }
        lines
    }

    fn shortcut(&self, command: &Command, cx: &Context<Self>) -> AnyElement {
        let (colors, shortcuts) = (palette(cx), &settings(cx).shortcuts);
        let id = command.id;
        let is_waiting = self.waiting.as_ref().is_some_and(|waiting| waiting.command == id);
        let key = keys::label_of(command, shortcuts, cx);
        let text = match (is_waiting, key) {
            (true, _) => "Press a key…".into(),
            (false, Some(key)) => key,
            (false, None) => "None".into(),
        };
        let name = format!("Shortcut of {}: {text}", command.label);
        let button = Button::new(id)
            .label(text)
            .accessibility_label(name)
            .min_w(px(110.))
            .when(is_waiting, |button| button.primary())
            .on_click(cx.listener(move |form, _, _, cx| form.wait_for_key(id, cx)));
        let rival = keys::rival(command, shortcuts, cx);
        let rival = rival.map(|other| small_text(format!("Also {}", other.label), colors.warning));
        let reset = icon_button(IconName::Undo2, "Use the Usual Shortcut", true, cx).on_click(
            cx.listener(move |form, _, _, cx| form.change(|settings| drop(settings.shortcuts.remove(id)), cx)),
        );
        let is_changed = shortcuts.contains_key(id);
        row(command.label)
            .children(rival)
            .child(button)
            .child(div().id(id).w(px(26.)).flex_none().when(is_changed, |place| place.child(reset)))
            .into_any_element()
    }
}
