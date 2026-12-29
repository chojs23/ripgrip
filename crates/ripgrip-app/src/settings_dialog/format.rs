//! The page about how SQL gets formatted, with an example that follows every change.

use gpui_kit::{AnyElement, App, Context, Entity, Window, div, prelude::*};
use ripgrip_db::{Engine, Settings};
use ripgrip_sql::{Letters, Lines, Style};
use uuid::Uuid;

use super::{
    Page, SettingsDialog,
    items::{Item, check, number, pick},
};
use crate::{
    editor::SqlEditor,
    language::tr,
    settings::settings,
    theme::{dp, palette},
    workspace::Workspace,
};

pub const ITEMS: [Item; 19] = [
    Item {
        id: "format-on-save",
        page: Page::Format,
        group: "",
        label: "Format SQL when it is saved",
        words: "automatic reformat",
        control: |_, label, cx| {
            check(label, settings(cx).format_on_save, |settings, on| settings.format_on_save = on, cx)
        },
    },
    Item {
        id: "format-keywords",
        page: Page::Format,
        group: "",
        label: "Case of keywords",
        words: "upper lower capital letters",
        control: |_, label, cx| {
            letters(label, "select", settings(cx).format.keywords, |settings, on| settings.format.keywords = on, cx)
        },
    },
    Item {
        id: "format-functions",
        page: Page::Format,
        group: "",
        label: "Case of functions",
        words: "upper lower capital letters",
        control: |_, label, cx| {
            letters(label, "count", settings(cx).format.functions, |settings, on| settings.format.functions = on, cx)
        },
    },
    Item {
        id: "format-types",
        page: Page::Format,
        group: "",
        label: "Case of types",
        words: "upper lower capital letters",
        control: |_, label, cx| {
            letters(label, "integer", settings(cx).format.types, |settings, on| settings.format.types = on, cx)
        },
    },
    Item {
        id: "format-width",
        page: Page::Format,
        group: "Wrapping",
        label: "Longest line",
        words: "wrap margin width right",
        control: |_, label, cx| {
            let (widths, width) = ([80, 100, 120, 140, 160, 200], settings(cx).format.width);
            pick(label, widths, width, number, |settings, width| settings.format.width = width, cx)
        },
    },
    Item {
        id: "format-blank-lines",
        page: Page::Format,
        group: "Wrapping",
        label: "Blank lines between statements",
        words: "empty space semicolon",
        control: |_, label, cx| {
            let name = |lines: Option<usize>| lines.map_or(tr!("As written").into(), number);
            let options = [None, Some(0), Some(1), Some(2)];
            let now = settings(cx).format.blank_lines;
            pick(label, options, now, name, |settings, lines| settings.format.blank_lines = lines, cx)
        },
    },
    Item {
        id: "format-lists",
        page: Page::Format,
        group: "Wrapping",
        label: "SELECT, SET, VALUES",
        words: "list columns items rows wrap break",
        control: |_, label, cx| lines(label, settings(cx).format.lists, |settings, on| settings.format.lists = on, cx),
    },
    Item {
        id: "format-conditions",
        page: Page::Format,
        group: "Wrapping",
        label: "AND and OR",
        words: "condition where wrap break",
        control: |_, label, cx| {
            lines(label, settings(cx).format.conditions, |settings, on| settings.format.conditions = on, cx)
        },
    },
    Item {
        id: "format-subqueries",
        page: Page::Format,
        group: "Wrapping",
        label: "Subqueries",
        words: "nested select wrap break",
        control: |_, label, cx| {
            lines(label, settings(cx).format.subqueries, |settings, on| settings.format.subqueries = on, cx)
        },
    },
    Item {
        id: "format-cases",
        page: Page::Format,
        group: "Wrapping",
        label: "CASE",
        words: "when then else wrap break",
        control: |_, label, cx| lines(label, settings(cx).format.cases, |settings, on| settings.format.cases = on, cx),
    },
    Item {
        id: "format-below",
        page: Page::Format,
        group: "Wrapping",
        label: "Long lists start below their keyword",
        words: "new line first item",
        control: |_, label, cx| {
            check(label, settings(cx).format.starts_below, |settings, on| settings.format.starts_below = on, cx)
        },
    },
    Item {
        id: "format-commas",
        page: Page::Format,
        group: "Wrapping",
        label: "Commas start the line",
        words: "leading comma first",
        control: |_, label, cx| {
            check(label, settings(cx).format.commas_first, |settings, on| settings.format.commas_first = on, cx)
        },
    },
    Item {
        id: "format-operators",
        page: Page::Format,
        group: "Wrapping",
        label: "AND and OR end the line",
        words: "trailing operator condition",
        control: |_, label, cx| {
            check(label, settings(cx).format.operators_last, |settings, on| settings.format.operators_last = on, cx)
        },
    },
    Item {
        id: "format-on",
        page: Page::Format,
        group: "Wrapping",
        label: "ON gets its own line",
        words: "join condition using",
        control: |_, label, cx| {
            check(label, settings(cx).format.on_below, |settings, on| settings.format.on_below = on, cx)
        },
    },
    Item {
        id: "format-indent",
        page: Page::Format,
        group: "Alignment",
        label: "Indentation",
        words: "spaces tab width",
        control: |_, label, cx| {
            let indent = settings(cx).format.indent;
            pick(label, [2, 3, 4, 8], indent, number, |settings, indent| settings.format.indent = indent, cx)
        },
    },
    Item {
        id: "format-joins",
        page: Page::Format,
        group: "Alignment",
        label: "Joins are indented",
        words: "from join",
        control: |_, label, cx| {
            check(label, settings(cx).format.indent_joins, |settings, on| settings.format.indent_joins = on, cx)
        },
    },
    Item {
        id: "format-aliases",
        page: Page::Format,
        group: "Alignment",
        label: "Names after AS are aligned",
        words: "alias align column",
        control: |_, label, cx| {
            check(label, settings(cx).format.align_aliases, |settings, on| settings.format.align_aliases = on, cx)
        },
    },
    Item {
        id: "format-new-types",
        page: Page::Format,
        group: "Alignment",
        label: "Types of new columns are aligned",
        words: "create table align column",
        control: |_, label, cx| {
            check(label, settings(cx).format.align_types, |settings, on| settings.format.align_types = on, cx)
        },
    },
    Item {
        id: "format-values",
        page: Page::Format,
        group: "Alignment",
        label: "Values of SET are aligned",
        words: "update align equals",
        control: |_, label, cx| {
            check(label, settings(cx).format.align_values, |settings, on| settings.format.align_values = on, cx)
        },
    },
];

fn letters(
    label: &'static str,
    example: &'static str,
    now: Letters,
    set: fn(&mut Settings, Letters),
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let name = move |letters| match letters {
        Letters::Upper => example.to_uppercase().into(),
        Letters::Lower => example.into(),
        Letters::AsWritten => tr!("As written").into(),
    };
    pick(label, [Letters::Upper, Letters::Lower, Letters::AsWritten], now, name, set, cx)
}

fn lines(
    label: &'static str,
    now: Lines,
    set: fn(&mut Settings, Lines),
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let name = |lines| match lines {
        Lines::WhenLong => tr!("One line if it fits").into(),
        Lines::Always => tr!("Several lines").into(),
    };
    pick(label, [Lines::WhenLong, Lines::Always], now, name, set, cx)
}

/// It has a place for each of the settings.
const EXAMPLE: &str = "\
with recent as (select customer_id, count(*) as orders, max(made) as latest from orders group by customer_id)
select c.id, coalesce(c.name, 'unknown') as customer, cast(r.latest as date) as latest,
case when r.orders > 9 then 'often' else 'rarely' end as visits
from customers c left join recent r on r.customer_id = c.id and r.orders > 1
where c.id in (select id from members) and c.city = 'Seoul' order by c.name;
update customers set city = 'Busan', changed_at = now() where id = 1;
create table members (id integer primary key, joined_on date not null);
insert into members values (1, '2026-01-02'), (2, '2026-03-04');";

/// Shows [`EXAMPLE`] as the settings want it.
pub struct Example {
    editor: Entity<SqlEditor>,
    style: Option<Style>,
}

impl Example {
    pub fn new(workspace: &Entity<Workspace>, window: &mut Window, cx: &mut App) -> Self {
        // Its tables are in no data source, so none is asked about them.
        let editor = cx.new(|cx| SqlEditor::viewer(Uuid::nil(), Engine::Postgres, workspace, window, cx));
        Self { editor, style: None }
    }

    pub fn draw(&mut self, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
        let style = settings(cx).format;
        if self.style != Some(style) {
            self.style = Some(style);
            let dialect = Engine::Postgres.dialect();
            let formatted = ripgrip_sql::format(EXAMPLE, 0..0, dialect, style).map(|edit| edit.text);
            self.editor.update(cx, |editor, cx| editor.set_text(formatted.unwrap_or_default(), window, cx));
        }
        let editor = self.editor.clone();
        let edge = palette(cx).border;
        div().w(dp(370.)).flex_none().h_full().border_l_1().border_color(edge).overflow_hidden().child(editor)
    }
}
