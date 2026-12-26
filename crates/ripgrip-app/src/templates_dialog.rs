//! Lets the user make templates: short words that the editor turns into longer SQL.

use std::ops::Range;

use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable as _, ScrollStrategy, SharedString, Subscription,
    UniformListScrollHandle, Window,
    assets::IconName,
    component::{
        WindowExt as _, h_flex,
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::*,
    uniform_list,
};
use ripgrip_db::{Engine, complete::Template};
use uuid::Uuid;

use crate::{
    editor::{Changed, SqlEditor},
    language::{self, tr},
    search_list::{self, Key, search_row},
    settings::{self, settings},
    theme::{SMALL_TEXT, TEXT, code_font, dp, palette},
    widgets::{Question, ask, dialog_footer, icon_button, icon_label, plain, spoken},
    workspace::Workspace,
};

const HEIGHT: f32 = 360.;

pub struct TemplatesDialog {
    workspace: Entity<Workspace>,
    /// Those of the user come first.
    rows: Vec<Row>,
    selected: usize,
    name: Entity<InputState>,
    text: Entity<SqlEditor>,
    scroll: UniformListScrollHandle,
    error: Option<String>,
    _typed: [Subscription; 2],
}

struct Row {
    template: Template,
    /// The usual text of a built-in template.
    usual: Option<String>,
}

impl Row {
    /// Whether it has to be saved.
    fn is_own(&self) -> bool {
        self.usual.as_ref() != Some(&self.template.text)
    }
}

impl TemplatesDialog {
    /// `new` is the text of a template to start with. The data source helps to write the SQL.
    pub fn open(
        workspace: &Entity<Workspace>,
        source: Option<Uuid>,
        new: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (id, engine) = match source.and_then(|id| workspace.read(cx).source(id)) {
            Some(source) if source.engine != Engine::Redis => (source.id, source.engine),
            _ => (Uuid::nil(), Engine::Postgres),
        };
        let dialog = cx.new(|cx| {
            let name = cx.new(|cx| InputState::new(window, cx).placeholder("today"));
            let text = cx.new(|cx| {
                let editor = SqlEditor::new(String::new(), id, engine, workspace, window, cx);
                editor.wrap_lines(window, cx).for_template()
            });
            let named = cx.subscribe(&name, |dialog: &mut Self, name, event, cx| {
                if matches!(event, InputEvent::Change) {
                    let name = name.read(cx).value().trim().to_owned();
                    dialog.change(|template| template.name = name, cx);
                }
            });
            let written = cx.subscribe(&text, |dialog: &mut Self, text, _: &Changed, cx| {
                let text = text.read(cx).text(cx).trim_end().to_owned();
                dialog.change(|template| template.text = text, cx);
            });
            let mut dialog = Self {
                workspace: workspace.clone(),
                rows: rows(&settings(cx).templates),
                selected: 0,
                name,
                text,
                scroll: UniformListScrollHandle::new(),
                error: None,
                _typed: [named, written],
            };
            match new {
                Some(text) => dialog.add(text, window, cx),
                None => dialog.select(0, window, cx),
            }
            dialog
        });
        window.open_dialog(cx, move |window_dialog, _, cx| {
            let (enter, click, escape) = (dialog.clone(), dialog.clone(), dialog.clone());
            let can_save = dialog.read(cx).problem().is_none();
            plain(window_dialog, dp(860.), cx)
                .title(tr!("Statement Templates"))
                .child(dialog.clone())
                .on_ok(move |_, _, cx| Self::save(&enter, cx))
                .on_cancel(move |_, window, cx| Self::may_close(&escape, window, cx))
                .footer(dialog_footer(tr!("Save"), can_save, move |window, cx| {
                    if Self::save(&click, cx) {
                        window.close_dialog(cx);
                    }
                }))
        });
    }

    fn own(&self) -> Vec<Template> {
        self.rows.iter().filter(|row| row.is_own()).map(|row| row.template.clone()).collect()
    }

    /// Escape also closes the completions, so pressing it once more must not lose the work.
    fn may_close(dialog: &Entity<Self>, window: &mut Window, cx: &mut App) -> bool {
        if dialog.read(cx).own() == settings(cx).templates {
            return true;
        }
        let message = tr!("What you have changed in the templates is not saved.").into();
        let question = Question { title: tr!("Discard Changes"), message, button: tr!("Discard") };
        ask(question, window, cx, |window, cx| window.close_dialog(cx));
        false
    }

    fn change(&mut self, change: impl FnOnce(&mut Template), cx: &mut Context<Self>) {
        change(&mut self.rows[self.selected].template);
        cx.notify();
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = index;
        let Row { template, usual } = &self.rows[index];
        let (Template { name, text }, is_built_in) = (template.clone(), usual.is_some());
        self.name.update(cx, |field, cx| field.set_value(name, window, cx));
        self.text.update(cx, |editor, cx| {
            let end = text.len();
            editor.set_text(text, window, cx);
            editor.go_to(end..end, cx);
        });
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        // The name of a built-in template is fixed.
        let focus = if is_built_in { self.text.focus_handle(cx) } else { self.name.focus_handle(cx) };
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        cx.notify();
    }

    fn add(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.rows.insert(0, Row { template: Template { name: String::new(), text }, usual: None });
        self.select(0, window, cx);
    }

    /// Takes a template of the user away, or gives a built-in one its usual text.
    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Row { template, usual } = &mut self.rows[self.selected];
        match usual {
            Some(usual) => template.text = usual.clone(),
            None => drop(self.rows.remove(self.selected)),
        }
        self.select(self.selected.min(self.rows.len() - 1), window, cx);
    }

    /// Why this cannot be saved.
    fn problem(&self) -> Option<String> {
        self.rows.iter().enumerate().find_map(|(index, Row { template: Template { name, text }, .. })| {
            let is_same = |other: &Row| other.template.name.eq_ignore_ascii_case(name);
            if name.is_empty() {
                Some(tr!("Type a short name for the new template").into())
            } else if !Template::is_name(name) {
                Some(tr!("The name {name} can only have letters, digits and _, and starts with no digit", name))
            } else if self.rows[..index].iter().any(is_same) {
                Some(tr!("There are two templates called {name}", name))
            } else {
                text.trim().is_empty().then(|| tr!("The template {name} has no text", name))
            }
        })
    }

    /// `false` if the dialog has to stay open.
    fn save(dialog: &Entity<Self>, cx: &mut App) -> bool {
        dialog.update(cx, |dialog, cx| {
            if dialog.problem().is_some() {
                return false;
            }
            let own = dialog.own();
            let saved = settings::change(&dialog.workspace, cx, |settings| settings.templates = own);
            dialog.error = saved.err().map(|error| {
                tr!("The templates could not be saved: {error}", error = language::message(&error.message))
            });
            cx.notify();
            dialog.error.is_none()
        })
    }

    fn on_key(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        self.select(key.step(self.selected, self.rows.len()), window, cx);
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let row = &self.rows[index];
        let Template { name, text } = &row.template;
        let label = SharedString::from(if name.is_empty() { tr!("New template").to_owned() } else { name.clone() });
        let text = SharedString::from(text.split_whitespace().take(20).collect::<Vec<_>>().join(" "));
        let origin = row.usual.as_ref().map(|_| if row.is_own() { tr!("Changed") } else { tr!("Built-in") });
        let small = |text: SharedString| div().text_size(SMALL_TEXT).text_color(colors.text_muted).child(text);
        search_row(index, label.clone(), index == self.selected, cx)
            .on_click(cx.listener(move |dialog, _, window, cx| dialog.select(index, window, cx)))
            .child(div().flex_none().font_family(code_font(cx)).child(label))
            .child(small(text).flex_1().min_w_0().truncate())
            .children(origin.map(|origin| small(origin.into()).flex_none()))
            .into_any_element()
    }
}

/// The templates of the user, and then the built-in ones, some of them with the text of the user.
fn rows(own: &[Template]) -> Vec<Row> {
    let mut own = own.to_vec();
    let built_in: Vec<Row> = Template::built_in()
        .map(|usual| {
            let changed = own.iter().position(|own| own.name.eq_ignore_ascii_case(&usual.name));
            let text = changed.map_or_else(|| usual.text.clone(), |index| own.remove(index).text);
            Row { template: Template { name: usual.name, text }, usual: Some(usual.text) }
        })
        .collect();
    own.into_iter().map(|template| Row { template, usual: None }).chain(built_in).collect()
}

impl Render for TemplatesDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let rows = cx.processor(|dialog, range: Range<usize>, _, cx| {
            range.map(|index| dialog.row(index, cx)).collect::<Vec<_>>()
        });
        let list = uniform_list("templates", self.rows.len(), rows).track_scroll(&self.scroll).size_full();
        let list = div().flex_1().min_h_0().child(list).vertical_scrollbar(&self.scroll);

        let row = &self.rows[self.selected];
        let is_built_in = row.usual.is_some();
        let add = icon_button(IconName::Plus, tr!("New Template"), true, cx)
            .on_click(cx.listener(|dialog, _, window, cx| dialog.add(String::new(), window, cx)));
        let remove = match is_built_in {
            true => icon_button(IconName::Undo2, tr!("Use the Usual Text"), row.is_own(), cx),
            false => icon_button(IconName::Trash, tr!("Delete Template"), true, cx),
        };
        let remove = remove.on_click(cx.listener(|dialog, _, window, cx| dialog.remove(window, cx)));

        // The arrow keys in the field of the name move through the list.
        let name = div()
            .key_context(search_list::CONTEXT)
            .on_action(cx.listener(Self::on_key))
            .child(Input::new(&self.name).aria_label(tr!("Name")).disabled(is_built_in));
        let editor = div()
            .flex_1()
            .min_h_0()
            .p(dp(6.))
            .rounded(dp(6.))
            .overflow_hidden()
            .bg(colors.island)
            .child(self.text.clone());
        let left = v_flex()
            .w(dp(330.))
            .h_full()
            .flex_none()
            .gap(dp(4.))
            .child(h_flex().gap(dp(4.)).child(add).child(remove))
            .child(list);
        let right = v_flex().flex_1().min_w_0().h_full().gap(dp(8.)).child(name).child(editor).child(
            spoken(tr!(
                "Tab goes through the places written as ${}. A place can start with a text, as in ${orders}, and \
                    those with the same text are filled in together. Surround With puts the selected SQL into \
                    ${selected}."
            ))
            .text_size(SMALL_TEXT)
            .text_color(colors.text_muted),
        );
        let message = match (&self.error, self.problem()) {
            (Some(error), _) => Some(icon_label(IconName::CircleAlert, error.clone(), colors.danger)),
            (None, problem) => problem.map(|problem| icon_label(IconName::Info, problem, colors.text_muted)),
        };
        v_flex()
            .text_size(TEXT)
            .gap(dp(8.))
            .child(h_flex().items_stretch().h(dp(HEIGHT)).gap(dp(12.)).child(left).child(right))
            // Always there, so that the dialog does not jump while somebody types.
            .child(div().h(dp(20.)).children(message))
    }
}
