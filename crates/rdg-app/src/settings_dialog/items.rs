//! The settings, each with its name, its page and the control that changes it.

use gpui_kit::{
    AnyElement, App, Context, SharedString,
    component::{button::Button, checkbox::Checkbox},
    prelude::*,
};
use rdg_db::{Keywords, Settings};

use crate::{
    settings::settings,
    settings_dialog::{Page, SettingsDialog},
    templates_dialog::TemplatesDialog,
    widgets::choice,
};

pub struct Item {
    pub id: &'static str,
    pub page: Page,
    pub label: &'static str,
    /// What else somebody may call it.
    words: &'static str,
    /// Gets the label too, as a screen reader needs it for the control.
    pub control: fn(&SettingsDialog, &'static str, &mut Context<SettingsDialog>) -> AnyElement,
}

impl Item {
    /// All that the search looks at.
    pub fn text(&self) -> String {
        format!("{} {} {}", self.label, self.words, self.page.title())
    }
}

/// Everything but the shortcuts. The search of the whole app finds these too.
pub const ITEMS: &[Item] = &[
    Item {
        id: "code-size",
        page: Page::Appearance,
        label: "Font size of SQL and data",
        words: "text letters zoom",
        control: |_, label, cx| {
            let sizes = [10, 11, 12, 13, 14, 15, 16, 18, 20, 22, 24];
            pick(label, sizes, settings(cx).code_size, number, |settings, size| settings.code_size = size, cx)
        },
    },
    Item {
        id: "preview-tabs",
        page: Page::Tabs,
        label: "Show a table with a single click",
        words: "preview explorer",
        control: |_, label, cx| check(label, settings(cx).preview_tabs, |settings, on| settings.preview_tabs = on, cx),
    },
    Item {
        id: "column-names",
        page: Page::Editor,
        label: "Column names in front of inserted values",
        words: "hints inlay insert",
        control: |_, label, cx| check(label, settings(cx).column_names, |settings, on| settings.column_names = on, cx),
    },
    Item {
        id: "templates",
        page: Page::Editor,
        label: "Statement templates",
        words: "live snippets abbreviations",
        control: |_, _, cx| {
            let edit = cx.listener(|form: &mut SettingsDialog, _, window, cx| {
                TemplatesDialog::open(&form.workspace, form.source, None, window, cx);
            });
            let button = Button::new("templates").label("Edit…").accessibility_label("Edit Statement Templates");
            button.on_click(edit).into_any_element()
        },
    },
    Item {
        id: "format-keywords",
        page: Page::Editor,
        label: "Keywords of formatted SQL",
        words: "upper lower case capital style",
        control: |_, label, cx| {
            let options = [Keywords::Upper, Keywords::Lower, Keywords::AsWritten];
            let name = |keywords| match keywords {
                Keywords::Upper => "SELECT".into(),
                Keywords::Lower => "select".into(),
                Keywords::AsWritten => "As written".into(),
            };
            pick(label, options, settings(cx).format.keywords, name, |settings, on| settings.format.keywords = on, cx)
        },
    },
    Item {
        id: "format-indent",
        page: Page::Editor,
        label: "Indentation of formatted SQL",
        words: "spaces tab style",
        control: |_, label, cx| {
            let indent = settings(cx).format.indent;
            pick(label, [2, 3, 4, 8], indent, number, |settings, indent| settings.format.indent = indent, cx)
        },
    },
    Item {
        id: "format-width",
        page: Page::Editor,
        label: "Longest line of formatted SQL",
        words: "wrap margin width style",
        control: |_, label, cx| {
            let (widths, width) = ([80, 100, 120, 140, 160, 200], settings(cx).format.width);
            pick(label, widths, width, number, |settings, width| settings.format.width = width, cx)
        },
    },
    Item {
        id: "page-size",
        page: Page::Data,
        label: "Rows per page",
        words: "limit result count",
        control: |_, label, cx| {
            let (sizes, size) = ([100, 200, 500, 1_000, 2_000, 5_000, 10_000], settings(cx).page_size);
            pick(label, sizes, size, number, |settings, size| settings.page_size = size, cx)
        },
    },
];

fn number(number: impl ToString) -> SharedString {
    number.to_string().into()
}

/// A list to choose from.
fn pick<T: Copy + PartialEq + 'static>(
    label: &'static str,
    options: impl IntoIterator<Item = T>,
    current: T,
    name: impl Fn(T) -> SharedString + 'static,
    set: fn(&mut Settings, T),
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let form = cx.entity();
    let choose = move |value, cx: &mut App| {
        form.update(cx, |form, cx| form.change(|settings| set(settings, value), cx));
    };
    choice(label, options, current, name, move |value, _, cx| choose(value, cx)).into_any_element()
}

fn check(label: &'static str, on: bool, set: fn(&mut Settings, bool), cx: &mut Context<SettingsDialog>) -> AnyElement {
    let change = cx.listener(move |form: &mut SettingsDialog, on: &bool, _, cx| {
        let on = *on;
        form.change(|settings| set(settings, on), cx);
    });
    Checkbox::new(label).accessibility_label(label).checked(on).on_change(change).into_any_element()
}
