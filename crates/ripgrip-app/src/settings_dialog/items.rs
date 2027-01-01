//! The settings, each with its name, its page and the control that changes it.

use std::{iter, sync::LazyLock};

use gpui_kit::{
    Anchor, AnyElement, App, Context, Entity, Rems, SharedString, Subscription, TestSupportExt as _, Window,
    assets::IconName,
    component::{
        ActiveTheme as _, Colorize as _, IndexPath,
        button::Button,
        color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
        h_flex,
        searchable_list::SearchableVec,
        select::{Select, SelectEvent, SelectState},
    },
    div,
    prelude::*,
};
use ripgrip_db::{
    AfterClosing, Dates, Digits, Keymap, Language, Look, NewVersions, Nulls, Qualify, RunScope, Settings, TabsPlace,
    ThemeMode, code::Check,
};

use crate::{
    about,
    app::ZOOMS,
    csv_styles_dialog::CsvStylesDialog,
    language::{self, time_span, tr},
    line_dialog::ask_with_hint,
    mcp_server::McpDialog,
    settings::settings,
    settings_dialog::{Page, SettingsDialog, format, proxy::ProxyDialog},
    templates_dialog::TemplatesDialog,
    theme::{self, PAINTS, dp, palette},
    themes,
    updates::Updates,
    widgets::{choice_from, icon_button, small_text, switch},
};

pub struct Item {
    pub id: &'static str,
    pub page: Page,
    /// What it stands under on its page, in English. Empty if it needs no title.
    pub group: &'static str,
    /// In English. [`Self::name`] is what the user sees.
    pub label: &'static str,
    /// What else somebody may call it.
    pub words: &'static str,
    pub control: Control,
}

/// Makes the control that changes the setting. It gets the label too, as a screen reader needs it.
pub type Control = fn(&SettingsDialog, &'static str, &mut Context<SettingsDialog>) -> AnyElement;

impl Item {
    pub fn name(&self) -> &'static str {
        language::text(self.label)
    }

    pub fn group(&self) -> &'static str {
        if self.group.is_empty() { "" } else { language::text(self.group) }
    }

    /// What the name does not say.
    pub fn help(&self) -> Option<&'static str> {
        Some(match self.id {
            "keeps-old-rows" => tr!("Rows changed by UPDATE and DELETE are kept on this computer for 7 days"),
            "asks-before-risks" => tr!("Changes that lose data, or keep others waiting on a large table"),
            "digits" | "dates" => tr!("For display only. Editing and copying use the original value."),
            "tell-after" => tr!("Shown while you are in another app"),
            "new-versions" => tr!("Updates are installed when you quit ripgrip"),
            "match-case" => tr!("Keywords and functions are found in any case"),
            "import-theme" => tr!("To share a theme, select Export… in its menu"),
            _ => return None,
        })
    }

    pub fn is_gallery(&self) -> bool {
        matches!(self.id, "light-theme" | "dark-theme")
    }

    /// All that the search looks at. The English words help those who know them from elsewhere.
    pub fn text(&self) -> String {
        let (name, words) = (self.name(), language::text(self.words));
        format!("{name} {} {words} {} {}", self.label, self.words, self.page.title())
    }

    pub fn draw(&self, form: &SettingsDialog, cx: &mut Context<SettingsDialog>) -> AnyElement {
        (self.control)(form, self.name(), cx)
    }
}

/// Lists to choose from start at the same place in every row.
const CONTROL_WIDTH: Rems = dp(220.);

/// Everything but the shortcuts. The search of the whole app finds these too.
pub static ITEMS: LazyLock<Vec<Item>> = LazyLock::new(|| {
    let colors = PAINTS.iter().map(|paint| Item {
        id: paint.id,
        page: Page::Colors,
        group: match paint.id {
            "code"
            | "keyword"
            | "string"
            | "number"
            | "comment"
            | "function"
            | "property"
            | "current-line"
            | "line-number"
            | "line-number-current"
            | "code-selection"
            | "usage"
            | "bracket" => "SQL Editor",
            "stripe" | "modified" | "inserted" | "deleted" => "Data",
            _ => "Interface",
        },
        label: paint.label,
        words: "color colour theme",
        control: |form, label, cx| form.color(label, cx),
    });
    let checks = Check::ALL.iter().map(|check| Item {
        id: check.id(),
        page: Page::Checks,
        group: "",
        label: check.title(),
        words: "check inspection warning underline problem",
        control: |form, label, cx| form.check(label, cx),
    });
    OTHERS.into_iter().chain(format::ITEMS).chain(checks).chain(colors).collect()
});

const OTHERS: [Item; 48] = [
    Item {
        id: "language",
        page: Page::Appearance,
        group: "",
        label: "Language",
        words: "translation english deutsch español français 한국어 日本語 中文",
        control: |_, label, cx| {
            // Everyone finds their own language, whatever the current one is.
            let name = |language| {
                let known = language::ALL.iter().find(|(known, _)| *known == language);
                known.map_or_else(|| tr!("Same as the system"), |(_, name)| name).into()
            };
            let options = iter::once(Language::System).chain(language::ALL.map(|(language, _)| language));
            pick(label, options, settings(cx).language, name, |settings, language| settings.language = language, cx)
        },
    },
    Item {
        id: "zoom",
        page: Page::Appearance,
        group: "",
        label: "Zoom",
        words: "scale size larger smaller",
        control: |_, label, cx| {
            let name = |zoom| format!("{zoom}%").into();
            pick(label, ZOOMS, settings(cx).zoom, name, |settings, zoom| settings.zoom = zoom, cx)
        },
    },
    Item {
        id: "theme",
        page: Page::Appearance,
        group: "Theme",
        label: "Theme mode",
        words: "dark light system mode colours colors",
        control: |_, label, cx| {
            let name = |look| match look {
                Look::System => tr!("Same as the system").into(),
                Look::Light => tr!("Light").into(),
                Look::Dark => tr!("Dark").into(),
            };
            let options = [Look::System, Look::Light, Look::Dark];
            pick(label, options, settings(cx).look, name, |settings, look| settings.look = look, cx)
        },
    },
    Item {
        id: "import-theme",
        page: Page::Appearance,
        group: "Theme",
        label: "Theme from a file",
        words: "import export share custom colours colors",
        control: |form, label, cx| form.import_button(label, cx),
    },
    Item {
        id: "light-theme",
        page: Page::Appearance,
        group: "Theme",
        label: "Light theme",
        words: "colours colors custom skin",
        control: |form, _, cx| form.gallery(ThemeMode::Light, cx),
    },
    Item {
        id: "dark-theme",
        page: Page::Appearance,
        group: "Theme",
        label: "Dark theme",
        words: "colours colors custom skin",
        control: |form, _, cx| form.gallery(ThemeMode::Dark, cx),
    },
    Item {
        id: "text-font",
        page: Page::Appearance,
        group: "Fonts",
        label: "Font",
        words: "typeface family interface",
        control: |form, label, _| form.text_font.control(label),
    },
    Item {
        id: "code-font",
        page: Page::Appearance,
        group: "Fonts",
        label: "Font of SQL and data",
        words: "typeface family editor mono code",
        control: |form, label, _| form.code_font.control(label),
    },
    Item {
        id: "code-size",
        page: Page::Appearance,
        group: "Fonts",
        label: "Font size of SQL and data",
        words: "text letters zoom",
        control: |_, label, cx| {
            let sizes = [10, 11, 12, 13, 14, 15, 16, 18, 20, 22, 24];
            pick(label, sizes, settings(cx).code_size, number, |settings, size| settings.code_size = size, cx)
        },
    },
    Item {
        id: "tabs-place",
        page: Page::Tabs,
        group: "",
        label: "Place of the tabs",
        words: "position vertical side left top",
        control: |_, label, cx| {
            let name = |place| match place {
                TabsPlace::Top => tr!("At the top").into(),
                TabsPlace::Left => tr!("On the left").into(),
            };
            let now = settings(cx).tabs_place;
            pick(label, [TabsPlace::Top, TabsPlace::Left], now, name, |settings, place| settings.tabs_place = place, cx)
        },
    },
    Item {
        id: "preview-tabs",
        page: Page::Tabs,
        group: "",
        label: "Show a table with a single click",
        words: "preview explorer",
        control: |_, label, cx| check(label, settings(cx).preview_tabs, |settings, on| settings.preview_tabs = on, cx),
    },
    Item {
        id: "tab-limit",
        page: Page::Tabs,
        group: "",
        label: "Most open tabs",
        words: "limit count maximum",
        control: |_, label, cx| {
            let limits = [None, Some(5), Some(10), Some(15), Some(20), Some(30), Some(50)];
            let name = |limit: Option<usize>| limit.map_or(tr!("No limit").into(), number);
            pick(label, limits, settings(cx).tab_limit, name, |settings, limit| settings.tab_limit = limit, cx)
        },
    },
    Item {
        id: "after-closing",
        page: Page::Tabs,
        group: "",
        label: "After closing a tab, show",
        words: "activate next left right recent",
        control: |_, label, cx| {
            let options = [AfterClosing::Right, AfterClosing::Left, AfterClosing::UsedLast];
            let name = |next| match next {
                AfterClosing::Right => tr!("The one to the right").into(),
                AfterClosing::Left => tr!("The one to the left").into(),
                AfterClosing::UsedLast => tr!("The one used last").into(),
            };
            let now = settings(cx).after_closing;
            pick(label, options, now, name, |settings, next| settings.after_closing = next, cx)
        },
    },
    Item {
        id: "column-names",
        page: Page::Editor,
        group: "Display",
        label: "Column names in INSERT values",
        words: "hints inlay insert",
        control: |_, label, cx| check(label, settings(cx).column_names, |settings, on| settings.column_names = on, cx),
    },
    Item {
        id: "wrap-lines",
        page: Page::Editor,
        group: "Display",
        label: "Wrap long lines",
        words: "soft break width",
        control: |_, label, cx| {
            check(label, settings(cx).editor.wrap_lines, |settings, on| settings.editor.wrap_lines = on, cx)
        },
    },
    Item {
        id: "spaces",
        page: Page::Editor,
        group: "Display",
        label: "Show spaces and tabs",
        words: "whitespace invisible dots",
        control: |_, label, cx| {
            check(label, settings(cx).editor.spaces, |settings, on| settings.editor.spaces = on, cx)
        },
    },
    Item {
        id: "indent-guides",
        page: Page::Editor,
        group: "Display",
        label: "Indent guides",
        words: "guides vertical",
        control: |_, label, cx| {
            check(label, settings(cx).editor.indent_guides, |settings, on| settings.editor.indent_guides = on, cx)
        },
    },
    Item {
        id: "pinned-lines",
        page: Page::Editor,
        group: "Display",
        label: "Sticky lines",
        words: "sticky scroll header",
        control: |_, label, cx| {
            check(label, settings(cx).editor.pinned_lines, |settings, on| settings.editor.pinned_lines = on, cx)
        },
    },
    Item {
        id: "wheel-zoom",
        page: Page::Editor,
        group: "Display",
        label: "Font size with Ctrl/Cmd + wheel",
        words: "mouse zoom scroll",
        control: |_, label, cx| {
            check(label, settings(cx).editor.wheel_zoom, |settings, on| settings.editor.wheel_zoom = on, cx)
        },
    },
    Item {
        id: "complete-while-typing",
        page: Page::Editor,
        group: "Completion",
        label: "Show completions while typing",
        words: "autocomplete suggest automatic popup intellisense arguments",
        control: |_, label, cx| {
            check(label, settings(cx).completing.while_typing, |settings, on| settings.completing.while_typing = on, cx)
        },
    },
    Item {
        id: "match-case",
        page: Page::Editor,
        group: "Completion",
        label: "Match the case of names",
        words: "autocomplete suggest capital upper lower sensitive",
        control: |_, label, cx| {
            check(label, settings(cx).completing.match_case, |settings, on| settings.completing.match_case = on, cx)
        },
    },
    Item {
        id: "all-schemas",
        page: Page::Editor,
        group: "Completion",
        label: "Offer names from",
        words: "autocomplete suggest objects tables current search path",
        control: |_, label, cx| {
            let name = |all| if all { tr!("All schemas").into() } else { tr!("The current schema").into() };
            let all = settings(cx).completing.all_schemas;
            pick(label, [true, false], all, name, |settings, all| settings.completing.all_schemas = all, cx)
        },
    },
    Item {
        id: "qualify",
        page: Page::Editor,
        group: "Completion",
        label: "Write the schema before names",
        words: "autocomplete suggest qualify qualified prefix",
        control: |_, label, cx| {
            let options = [Qualify::WhereNeeded, Qualify::Always, Qualify::Never];
            let name = |qualify| match qualify {
                Qualify::WhereNeeded => tr!("Only where needed").into(),
                Qualify::Always => tr!("Always").into(),
                Qualify::Never => tr!("Not at all").into(),
            };
            let now = settings(cx).completing.qualify;
            pick(label, options, now, name, |settings, qualify| settings.completing.qualify = qualify, cx)
        },
    },
    Item {
        id: "table-aliases",
        page: Page::Editor,
        group: "Completion",
        label: "Add an alias to tables",
        words: "autocomplete suggest short name from join",
        control: |_, label, cx| {
            check(
                label,
                settings(cx).completing.table_aliases,
                |settings, on| settings.completing.table_aliases = on,
                cx,
            )
        },
    },
    Item {
        id: "complete-by-name",
        page: Page::Editor,
        group: "Completion",
        label: "Sort suggestions by name",
        words: "autocomplete suggest alphabetically order",
        control: |_, label, cx| {
            check(label, settings(cx).completing.by_name, |settings, on| settings.completing.by_name = on, cx)
        },
    },
    Item {
        id: "complete-parentheses",
        page: Page::Editor,
        group: "Completion",
        label: "Add parentheses to functions",
        words: "autocomplete suggest brackets call",
        control: |_, label, cx| {
            check(label, settings(cx).completing.parentheses, |settings, on| settings.completing.parentheses = on, cx)
        },
    },
    Item {
        id: "vim-mode",
        page: Page::Editor,
        group: "Keyboard",
        label: "Vim mode",
        words: "vi modal keys emulation",
        control: |_, label, cx| check(label, settings(cx).vim_mode, |settings, on| settings.vim_mode = on, cx),
    },
    Item {
        id: "run-scope",
        page: Page::Editor,
        group: "Execution",
        label: "Without a selection, Execute runs",
        words: "caret cursor statement subquery script whole ask",
        control: |_, label, cx| {
            let options = [
                RunScope::StatementOrQuery,
                RunScope::Statement,
                RunScope::Query,
                RunScope::Rest,
                RunScope::Everything,
                RunScope::Ask,
            ];
            let name = |scope| match scope {
                RunScope::StatementOrQuery => tr!("The statement, or ask in a subquery").into(),
                RunScope::Statement => tr!("The statement at the caret").into(),
                RunScope::Query => tr!("The innermost query at the caret").into(),
                RunScope::Rest => tr!("From the caret to the end").into(),
                RunScope::Everything => tr!("The whole text").into(),
                RunScope::Ask => tr!("Ask each time").into(),
            };
            pick(label, options, settings(cx).run_scope, name, |settings, scope| settings.run_scope = scope, cx)
        },
    },
    Item {
        id: "results-in-editor",
        page: Page::Editor,
        group: "Execution",
        label: "Results below their statements",
        words: "output inline notebook in the editor",
        control: |_, label, cx| {
            check(label, settings(cx).results_in_editor, |settings, on| settings.results_in_editor = on, cx)
        },
    },
    Item {
        id: "asks-before-risks",
        page: Page::Editor,
        group: "Execution",
        label: "Ask before risky schema changes",
        words: "warn confirm drop truncate alter table lock danger",
        control: |_, label, cx| {
            let change = cx.listener(|form: &mut SettingsDialog, on: &bool, _, cx| {
                form.change(|settings| settings.asks_before_risks = *on, cx);
            });
            switch(label, settings(cx).asks_before_risks, change, cx).into_any_element()
        },
    },
    Item {
        id: "keeps-old-rows",
        page: Page::Editor,
        group: "Execution",
        label: "Keep old rows for undo",
        words: "undo rollback restore history backup changes",
        control: |_, label, cx| {
            let change = cx.listener(|form: &mut SettingsDialog, on: &bool, _, cx| form.keep_old_rows(*on, cx));
            switch(label, settings(cx).keeps_old_rows, change, cx).into_any_element()
        },
    },
    Item {
        id: "parameters",
        page: Page::Editor,
        group: "Parameters and Templates",
        label: "Ask for the values of parameters",
        words: "variables placeholders bind",
        control: |_, label, cx| {
            check(label, settings(cx).parameters.ask, |settings, on| settings.parameters.ask = on, cx)
        },
    },
    Item {
        id: "parameter-styles",
        page: Page::Editor,
        group: "Parameters and Templates",
        label: "Other forms of parameters",
        words: "variables placeholders pattern template ${name} {{name}} #{name} %(name)s",
        control: |_, label, cx| {
            let now = settings(cx).parameters.styles.clone();
            let name = if now.is_empty() { tr!("None").to_owned() } else { now.clone() };
            let edit = cx.listener(move |_, _, window, cx| {
                let form = cx.weak_entity();
                let hint = tr!("Such as ${name} {{name}} %(name)s");
                let texts = (tr!("Other Forms of Parameters"), tr!("Examples"), Some(hint.to_owned()));
                ask_with_hint(texts, now.clone(), window, cx, move |styles, _, cx| {
                    let styles = styles.trim().to_owned();
                    let _ = form.update(cx, |form: &mut SettingsDialog, cx| {
                        form.change(move |settings| settings.parameters.styles = styles, cx);
                    });
                });
            });
            Button::new("parameter-styles").label(name).accessibility_label(label).on_click(edit).into_any_element()
        },
    },
    Item {
        id: "templates",
        page: Page::Editor,
        group: "Parameters and Templates",
        label: "Statement templates",
        words: "live snippets abbreviations",
        control: |_, _, cx| {
            let edit = cx.listener(|form: &mut SettingsDialog, _, window, cx| {
                TemplatesDialog::open(&form.workspace, form.source, None, window, cx);
            });
            let button =
                Button::new("templates").label(tr!("Edit…")).accessibility_label(tr!("Edit Statement Templates"));
            button.on_click(edit).into_any_element()
        },
    },
    Item {
        id: "page-size",
        page: Page::Data,
        group: "",
        label: "Rows per page",
        words: "limit result count",
        control: |_, label, cx| {
            let (sizes, size) = ([100, 200, 500, 1_000, 2_000, 5_000, 10_000], settings(cx).page_size);
            pick(label, sizes, size, number, |settings, size| settings.page_size = size, cx)
        },
    },
    Item {
        id: "csv-formats",
        page: Page::Data,
        group: "",
        label: "CSV formats",
        words: "export import delimiter separator quotes encoding tsv",
        control: |_, _, cx| {
            let edit = cx.listener(|form: &mut SettingsDialog, _, window, cx| {
                CsvStylesDialog::open(&form.workspace, window, cx);
            });
            let button = Button::new("csv-formats").label(tr!("Edit…")).accessibility_label(tr!("Edit CSV Formats"));
            button.on_click(edit).into_any_element()
        },
    },
    Item {
        id: "digits",
        page: Page::Data,
        group: "Display",
        label: "Numbers",
        words: "digits group thousands separator decimal format",
        control: |_, label, cx| {
            let name = |digits: Digits| digits.group("1234567.5").unwrap_or("1234567.5".into()).into();
            let now = settings(cx).display.digits;
            pick(label, Digits::ALL, now, name, |settings, digits| settings.display.digits = digits, cx)
        },
    },
    Item {
        id: "dates",
        page: Page::Data,
        group: "Display",
        label: "Dates",
        words: "day month year time format",
        control: |_, label, cx| {
            let name = |dates: Dates| dates.arrange("2026-01-31").unwrap_or("2026-01-31".into()).into();
            let now = settings(cx).display.dates;
            pick(label, Dates::ALL, now, name, |settings, dates| settings.display.dates = dates, cx)
        },
    },
    Item {
        id: "nulls",
        page: Page::Data,
        group: "Display",
        label: "NULL values",
        words: "empty missing text",
        control: |_, label, cx| {
            let (now, name) = (settings(cx).display.nulls, |nulls: Nulls| nulls.text().into());
            pick(label, Nulls::ALL, now, name, |settings, nulls| settings.display.nulls = nulls, cx)
        },
    },
    Item {
        id: "stripes",
        page: Page::Data,
        group: "Display",
        label: "Every other row darker",
        words: "stripes zebra background color",
        control: |_, label, cx| {
            check(label, settings(cx).display.stripes, |settings, on| settings.display.stripes = on, cx)
        },
    },
    Item {
        id: "keymap",
        page: Page::Shortcuts,
        group: "",
        label: "Shortcuts as in",
        words: "keymap keys preset",
        control: |_, label, cx| {
            let name = |keymap| match keymap {
                Keymap::Usual => "ripgrip".into(),
                Keymap::DataGrip => "DataGrip".into(),
                Keymap::VsCode => "VS Code".into(),
            };
            let options = [Keymap::Usual, Keymap::DataGrip, Keymap::VsCode];
            pick(label, options, settings(cx).keymap, name, |settings, keymap| settings.keymap = keymap, cx)
        },
    },
    Item {
        id: "proxy",
        page: Page::Network,
        group: "",
        label: "Proxy",
        words: "http socks firewall company connection",
        control: |_, label, cx| {
            let now = settings(cx).proxy.as_ref();
            let now = now.map_or(tr!("None").into(), |proxy| format!("{}:{}", proxy.host, proxy.port));
            let edit = cx.listener(|_, _, window, cx| ProxyDialog::open(cx.weak_entity(), window, cx));
            Button::new("proxy").label(now).accessibility_label(label).on_click(edit).into_any_element()
        },
    },
    Item {
        id: "mcp-server",
        page: Page::Network,
        group: "",
        label: "MCP server",
        words: "ai tools claude agent assistant share",
        control: |_, _, cx| {
            let edit = cx.listener(|form: &mut SettingsDialog, _, window, cx| {
                McpDialog::open(&form.workspace, window, cx);
            });
            let button = Button::new("mcp-server").label(tr!("Edit…")).accessibility_label(tr!("Edit MCP Server"));
            button.on_click(edit).into_any_element()
        },
    },
    Item {
        id: "tell-after",
        page: Page::Notifications,
        group: "",
        label: "Notify about work longer than",
        words: "system notification background task long query finished",
        control: |_, label, cx| {
            let limits = [None, Some(5), Some(10), Some(30), Some(60), Some(300)];
            let name = |limit: Option<u32>| match limit {
                None => tr!("Never").into(),
                Some(seconds @ 0..60) => tr!("{seconds} s or longer", seconds).into(),
                Some(seconds) => tr!("{minutes} min or longer", minutes = seconds / 60).into(),
            };
            pick(label, limits, settings(cx).tell_after, name, |settings, limit| settings.tell_after = limit, cx)
        },
    },
    Item {
        id: "tell-transaction-after",
        page: Page::Notifications,
        group: "",
        label: "Notify about open transactions",
        words: "idle forgotten commit rollback locks",
        control: |_, label, cx| {
            let limits = [None, Some(60), Some(300), Some(600), Some(1800), Some(3600)];
            let name = |limit: Option<u32>| match limit {
                None => tr!("Never").into(),
                Some(seconds) => tr!("After {time} without use", time = time_span(seconds.into())).into(),
            };
            let set = |settings: &mut Settings, limit| settings.tell_transaction_after = limit;
            pick(label, limits, settings(cx).tell_transaction_after, name, set, cx)
        },
    },
    Item {
        id: "version",
        page: Page::Updates,
        group: "",
        label: "Version",
        words: "about release number build",
        control: |_, _, cx| small_text(about::version(), palette(cx).text_muted).into_any_element(),
    },
    Item {
        id: "update",
        page: Page::Updates,
        group: "",
        label: "Update",
        words: "upgrade newer latest release check",
        control: |_, _, cx| Updates::control(cx),
    },
    Item {
        id: "new-versions",
        page: Page::Updates,
        group: "",
        label: "New versions",
        words: "automatic update upgrade check",
        control: |_, label, cx| {
            let options = [NewVersions::Tell, NewVersions::Install, NewVersions::Ignore];
            let name = |choice| match choice {
                NewVersions::Tell => tr!("Notify me").into(),
                NewVersions::Install => tr!("Install automatically").into(),
                NewVersions::Ignore => tr!("Do not check").into(),
            };
            let set = |settings: &mut Settings, choice| settings.new_versions = choice;
            pick(label, options, settings(cx).new_versions, name, set, cx)
        },
    },
];

/// Picks one of the [`PAINTS`].
pub(super) struct ColorChoice {
    picker: Entity<ColorPickerState>,
    _picked: Subscription,
}

impl ColorChoice {
    pub fn all(window: &mut Window, cx: &mut Context<SettingsDialog>) -> Vec<Self> {
        let choices = PAINTS.iter().map(|paint| {
            let color = paint.now(cx);
            let picker = cx.new(|cx| ColorPickerState::new(window, cx).default_value(color));
            let picked = cx.subscribe(&picker, |form, _, ColorPickerEvent::Change(color), cx| {
                let Some(color) = color else { return };
                let (color, mode) = (Some(color.to_hex()), theme::mode(cx));
                form.change(|settings| themes::paint(paint, color, mode, settings), cx);
            });
            Self { picker, _picked: picked }
        });
        choices.collect()
    }
}

impl SettingsDialog {
    /// The colours can change without the pickers, such as with the theme.
    pub(super) fn follow_colors(&self, window: &mut Window, cx: &mut Context<Self>) {
        for (paint, ColorChoice { picker, .. }) in PAINTS.iter().zip(&self.colors) {
            let color = paint.now(cx);
            if picker.read(cx).value().is_none_or(|shown| shown.to_hex() != color.to_hex()) {
                picker.update(cx, |picker, cx| picker.set_value(color, window, cx));
            }
        }
    }

    fn check(&self, label: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let check = Check::ALL.into_iter().find(|check| language::text(check.title()) == label).expect("made from it");
        let is_on = !settings(cx).ignored_checks.contains(check.id());
        let change = cx.listener(move |form, on: &bool, _, cx| {
            let on = *on;
            let change = |settings: &mut Settings| match on {
                true => settings.ignored_checks.remove(check.id()),
                false => settings.ignored_checks.insert(check.id().to_owned()),
            };
            form.change(|settings| _ = change(settings), cx);
        });
        switch(label, is_on, change, cx).into_any_element()
    }

    fn color(&self, label: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let index = PAINTS.iter().position(|paint| language::text(paint.label) == label).expect("made from it");
        let (paint, mode) = (&PAINTS[index], theme::mode(cx));
        let is_changed = themes::is_painted(paint, mode, settings(cx));
        let reset = cx.listener(move |form, _, _, cx| {
            form.change(|settings| themes::paint(paint, None, mode, settings), cx);
        });
        let reset = icon_button(IconName::Undo2, tr!("Use the Usual Color"), true, cx).on_click(reset);
        let picker = ColorPicker::new(&self.colors[index].picker).accessibility_label(label).anchor(Anchor::TopRight);
        h_flex()
            .gap(dp(8.))
            .children(is_changed.then_some(reset))
            .child(div().id(label).aria_label(label).test_support().child(picker))
            .into_any_element()
    }
}

type FontList = SelectState<SearchableVec<SharedString>>;

/// All fonts of the computer to choose from.
pub(super) struct FontChoice {
    list: Entity<FontList>,
    _chosen: Subscription,
}

impl FontChoice {
    /// The first font is the usual one, which the settings do not name.
    pub fn new(
        usual: &'static str,
        current: Option<&str>,
        comes_first: fn(&str) -> bool,
        set: fn(&mut Settings, Option<String>),
        window: &mut Window,
        cx: &mut Context<SettingsDialog>,
    ) -> Self {
        let mut fonts = cx.text_system().all_font_names();
        // Fonts with a dot are for the system itself.
        fonts.retain(|name| name != usual && !name.starts_with('.'));
        fonts.sort_by_key(|name| (!comes_first(name), name.to_lowercase()));
        let fonts: Vec<_> = [usual.to_owned()].into_iter().chain(fonts).map(SharedString::from).collect();
        let place = fonts.iter().position(|name| Some(name.as_ref()) == current).unwrap_or_default();
        let list = cx.new(|cx| {
            SelectState::new(SearchableVec::new(fonts), Some(IndexPath::new(place)), window, cx).searchable(true)
        });
        let chosen = cx.subscribe(&list, move |form, _, SelectEvent::Confirm(font): &SelectEvent<_>, cx| {
            let font = font.as_ref().filter(|font| *font != usual).map(|font: &SharedString| font.to_string());
            form.change(|settings| set(settings, font), cx);
        });
        Self { list, _chosen: chosen }
    }

    fn control(&self, label: &'static str) -> AnyElement {
        let list = Select::new(&self.list).accessibility_label(label).search_placeholder(tr!("Name of a font"));
        div().w(CONTROL_WIDTH).child(list).into_any_element()
    }
}

pub(super) fn text_font(window: &mut Window, cx: &mut Context<SettingsDialog>) -> FontChoice {
    let current = settings(cx).text_font.clone();
    FontChoice::new(
        theme::TEXT_FONT,
        current.as_deref(),
        |_| false,
        |settings, font| settings.text_font = font,
        window,
        cx,
    )
}

pub(super) fn code_font(window: &mut Window, cx: &mut Context<SettingsDialog>) -> FontChoice {
    let current = settings(cx).code_font.clone();
    // Whether all letters are as wide is only known after loading every font. The names tell enough.
    let is_for_code = |name: &str| {
        let words = ["Mono", tr!("Code"), "Consol", "Courier", "Menlo", "Monaco", "Terminal", "Typewriter"];
        words.iter().any(|word| name.contains(word))
    };
    FontChoice::new(
        theme::CODE_FONT,
        current.as_deref(),
        is_for_code,
        |settings, font| settings.code_font = font,
        window,
        cx,
    )
}

pub fn number(number: impl ToString) -> SharedString {
    number.to_string().into()
}

/// A list to choose from.
pub fn pick<T: Copy + PartialEq + 'static>(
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
    let button = Button::new(label).accessibility_label(label).min_w(CONTROL_WIDTH).bg(cx.theme().input_background());
    choice_from(button, options, current, name, move |value, _, cx| choose(value, cx)).into_any_element()
}

pub fn check(
    label: &'static str,
    on: bool,
    set: fn(&mut Settings, bool),
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let change = cx.listener(move |form: &mut SettingsDialog, on: &bool, _, cx| {
        let on = *on;
        form.change(|settings| set(settings, on), cx);
    });
    switch(label, on, change, cx).into_any_element()
}
