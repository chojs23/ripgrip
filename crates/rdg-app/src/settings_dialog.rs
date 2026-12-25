//! Lets the user change the text size, the page size and the shortcuts. Every change takes
//! effect at once.

use gpui_kit::{
    AnyElement, App, Context, Div, Entity, FontWeight, SharedString, Subscription, Window,
    assets::IconName,
    component::{
        WindowExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex, v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    px,
};
use rdg_db::{Keywords, Settings};
use uuid::Uuid;

use crate::{
    keys::{self, Area, Command, Shortcuts},
    settings::{self, settings},
    templates_dialog::TemplatesDialog,
    theme::{SMALL_TEXT, TEXT, palette},
    widgets::{choice, dialog_button, icon_button, icon_label, plain, small_text},
    workspace::Workspace,
};

const CODE_SIZES: [u32; 11] = [10, 11, 12, 13, 14, 15, 16, 18, 20, 22, 24];
const INDENTS: [usize; 4] = [2, 3, 4, 8];
const WIDTHS: [usize; 6] = [80, 100, 120, 140, 160, 200];
const PAGE_SIZES: [usize; 7] = [100, 200, 500, 1_000, 2_000, 5_000, 10_000];

pub struct SettingsDialog {
    workspace: Entity<Workspace>,
    /// The one that the user works with.
    source: Option<Uuid>,
    /// The command that the next key press is for.
    waiting: Option<Waiting>,
    error: Option<String>,
}

struct Waiting {
    command: &'static str,
    /// Gets the key before any shortcut does.
    _keys: Subscription,
}

impl SettingsDialog {
    pub fn open(workspace: &Entity<Workspace>, source: Option<Uuid>, window: &mut Window, cx: &mut App) {
        let form = cx.new(|_| Self { workspace: workspace.clone(), source, waiting: None, error: None });
        window.open_dialog(cx, move |dialog, _, cx| {
            let close = Button::new("close").label("Close").primary();
            let close = dialog_button(close, |window, cx| window.close_dialog(cx));
            plain(dialog, cx)
                .w(px(620.))
                .title("Settings")
                .child(form.clone())
                .footer(h_flex().justify_end().child(close))
        });
    }

    fn change(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        let saved = settings::change(&self.workspace, cx, change);
        self.error = saved.err().map(|error| format!("The settings could not be saved: {}", error.message));
        cx.notify();
    }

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

    fn shortcut(&self, command: &Command, shortcuts: &Shortcuts, cx: &Context<Self>) -> AnyElement {
        let colors = palette(cx);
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

/// A line of the form, with the name at the left.
fn row(name: &'static str) -> Div {
    h_flex().h(px(32.)).flex_none().gap(px(8.)).child(div().flex_1().min_w_0().truncate().child(name))
}

fn heading(text: &'static str) -> Div {
    div().pt(px(8.)).font_weight(FontWeight::SEMIBOLD).child(text)
}

impl Render for SettingsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let Settings { code_size, page_size, column_names, preview_tabs, format, shortcuts, .. } = settings(cx).clone();
        let (form, other) = (cx.entity(), cx.entity());
        let code_size = choice(
            "Font Size",
            CODE_SIZES,
            code_size,
            |size| size.to_string().into(),
            move |size, _, cx| {
                form.update(cx, |form, cx| form.change(|settings| settings.code_size = size, cx));
            },
        );
        let rows = |count: usize| SharedString::from(count.to_string());
        let page_size = choice("Rows per Page", PAGE_SIZES, page_size, rows, move |size, _, cx| {
            other.update(cx, |form, cx| form.change(|settings| settings.page_size = size, cx));
        });

        let column_names = Checkbox::new("column-names")
            .accessibility_label("Column names in front of inserted values")
            .checked(column_names)
            .on_change(cx.listener(|form, on: &bool, _, cx| {
                let on = *on;
                form.change(|settings| settings.column_names = on, cx);
            }));
        let preview_tabs = Checkbox::new("preview-tabs")
            .accessibility_label("Show a table with a single click")
            .checked(preview_tabs)
            .on_change(cx.listener(|form, on: &bool, _, cx| {
                let on = *on;
                form.change(|settings| settings.preview_tabs = on, cx);
            }));

        let form = cx.entity();
        let keywords = choice(
            "Keywords",
            [Keywords::Upper, Keywords::Lower, Keywords::AsWritten],
            format.keywords,
            |keywords| match keywords {
                Keywords::Upper => "SELECT".into(),
                Keywords::Lower => "select".into(),
                Keywords::AsWritten => "As written".into(),
            },
            move |keywords, _, cx| {
                form.update(cx, |form, cx| form.change(|settings| settings.format.keywords = keywords, cx));
            },
        );
        let form = cx.entity();
        let indent = choice("Indentation", INDENTS, format.indent, rows, move |indent, _, cx| {
            form.update(cx, |form, cx| form.change(|settings| settings.format.indent = indent, cx));
        });
        let form = cx.entity();
        let width = choice("Longest Line", WIDTHS, format.width, rows, move |width, _, cx| {
            form.update(cx, |form, cx| form.change(|settings| settings.format.width = width, cx));
        });

        let templates = Button::new("templates")
            .label("Edit…")
            .accessibility_label("Edit Statement Templates")
            .on_click(cx.listener(|form, _, window, cx| {
                TemplatesDialog::open(&form.workspace, form.source, None, window, cx);
            }));

        let mut lines = Vec::new();
        for area in Area::ALL {
            lines.push(heading(area.title()).into_any_element());
            let commands = keys::commands(cx).iter().filter(|command| command.area == area);
            lines.extend(commands.map(|command| self.shortcut(command, &shortcuts, cx)));
        }
        let hint = "Click a shortcut and press the new key. Backspace takes it away, and Escape keeps the old one.";
        let list = v_flex().id("shortcuts").max_h(px(288.)).overflow_y_scroll().pr(px(12.)).children(lines);
        let error = self.error.clone().map(|error| icon_label(IconName::CircleAlert, error, colors.danger));
        v_flex()
            .text_size(TEXT)
            .child(row("Font size of SQL and data").child(code_size))
            .child(row("Rows per page").child(page_size))
            .child(row("Column names in front of inserted values").child(column_names))
            .child(row("Show a table with a single click").child(preview_tabs))
            .child(
                row("Formatted SQL")
                    .child(small_text("Keywords", colors.text_muted))
                    .child(keywords)
                    .child(small_text("Indentation", colors.text_muted))
                    .child(indent)
                    .child(small_text("Longest line", colors.text_muted))
                    .child(width),
            )
            .child(row("Statement templates").child(templates))
            .child(div().pt(px(8.)).text_size(SMALL_TEXT).text_color(colors.text_muted).child(hint))
            .child(list)
            .children(error)
    }
}
