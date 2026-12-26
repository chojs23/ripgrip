//! Lets the user make styles of CSV files, for exports and imports.

use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable as _, SharedString, Subscription, Window,
    assets::IconName,
    component::{
        WindowExt as _,
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{Charset, CsvStyle, LineBreak};

use crate::{
    language::{self, tr},
    search_list::{self, Key, search_row},
    settings::{self, settings},
    source_dialog::row,
    theme::{TEXT, code_font, dp, palette},
    widgets::{Question, ask, choice, dialog_footer, icon_button, icon_label, plain, small_text, spoken},
    workspace::Workspace,
};

pub struct CsvStylesDialog {
    workspace: Entity<Workspace>,
    styles: Vec<CsvStyle>,
    /// Without styles, this points to none.
    selected: usize,
    name: Entity<InputState>,
    delimiter: Entity<InputState>,
    null: Entity<InputState>,
    /// What is in the field of the delimiter is none.
    has_no_delimiter: bool,
    error: Option<String>,
    _typed: [Subscription; 3],
}

impl CsvStylesDialog {
    pub fn open(workspace: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
        let dialog = cx.new(|cx| {
            let mut field = || cx.new(|cx| InputState::new(window, cx));
            let (name, delimiter, null) = (field(), field(), field());
            let follow = |field: &Entity<InputState>, change: fn(&mut Self, String), cx: &mut Context<Self>| {
                cx.subscribe(field, move |dialog: &mut Self, field, event, cx| {
                    if matches!(event, InputEvent::Change) && dialog.selected < dialog.styles.len() {
                        change(dialog, field.read(cx).value().to_string());
                        cx.notify();
                    }
                })
            };
            let typed = [
                follow(&name, |dialog, text| dialog.style().name = text.trim().to_owned(), cx),
                follow(&delimiter, Self::type_delimiter, cx),
                follow(&null, |dialog, text| dialog.style().null = text, cx),
            ];
            let mut dialog = Self {
                workspace: workspace.clone(),
                styles: settings(cx).csv_styles.clone(),
                selected: 0,
                name,
                delimiter,
                null,
                has_no_delimiter: false,
                error: None,
                _typed: typed,
            };
            dialog.select(0, window, cx);
            dialog
        });
        window.open_dialog(cx, move |window_dialog, _, cx| {
            let (enter, click, escape) = (dialog.clone(), dialog.clone(), dialog.clone());
            let can_save = dialog.read(cx).problem().is_none();
            plain(window_dialog, dp(780.), cx)
                .title(tr!("CSV Formats"))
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

    fn may_close(dialog: &Entity<Self>, window: &mut Window, cx: &mut App) -> bool {
        if dialog.read(cx).styles == settings(cx).csv_styles {
            return true;
        }
        let message = tr!("What you have changed in the formats is not saved.").into();
        let question = Question { title: tr!("Discard Changes"), message, button: tr!("Discard") };
        ask(question, window, cx, |window, cx| window.close_dialog(cx));
        false
    }

    /// The selected one. The caller knows that there is one.
    fn style(&mut self) -> &mut CsvStyle {
        &mut self.styles[self.selected]
    }

    fn type_delimiter(&mut self, text: String) {
        let delimiter = CsvStyle::delimiter_from(&text);
        self.has_no_delimiter = delimiter.is_none();
        if let Some(delimiter) = delimiter {
            self.style().delimiter = delimiter;
        }
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = index;
        self.has_no_delimiter = false;
        cx.notify();
        let Some(style) = self.styles.get(index) else { return };
        let texts = [style.name.clone(), style.delimiter_text(), style.null.clone()];
        for (field, text) in [&self.name, &self.delimiter, &self.null].into_iter().zip(texts) {
            field.update(cx, |field, cx| field.set_value(text, window, cx));
        }
        let focus = self.name.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.styles.push(CsvStyle::default());
        self.select(self.styles.len() - 1, window, cx);
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.styles.remove(self.selected);
        self.select(self.selected.min(self.styles.len().saturating_sub(1)), window, cx);
    }

    /// Why this cannot be saved.
    fn problem(&self) -> Option<String> {
        if self.has_no_delimiter {
            return Some(tr!("The delimiter has to be a single character, such as ; or ^. A tab is \\t").into());
        }
        self.styles.iter().enumerate().find_map(|(index, CsvStyle { name, .. })| {
            if name.is_empty() {
                Some(tr!("Type a name for the new format").into())
            } else {
                let is_same = |other: &CsvStyle| other.name == *name;
                self.styles[..index].iter().any(is_same).then(|| tr!("There are two formats called {name}", name))
            }
        })
    }

    /// `false` if the dialog has to stay open.
    fn save(dialog: &Entity<Self>, cx: &mut App) -> bool {
        dialog.update(cx, |dialog, cx| {
            if dialog.problem().is_some() {
                return false;
            }
            let styles = dialog.styles.clone();
            let saved = settings::change(&dialog.workspace, cx, |settings| settings.csv_styles = styles);
            dialog.error = saved
                .err()
                .map(|error| tr!("The formats could not be saved: {error}", error = language::message(&error.message)));
            cx.notify();
            dialog.error.is_none()
        })
    }

    fn on_key(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        if !self.styles.is_empty() {
            self.select(key.step(self.selected, self.styles.len()), window, cx);
        }
    }

    fn list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows = self.styles.iter().enumerate().map(|(index, style)| {
            let label = if style.name.is_empty() { tr!("New format").to_owned() } else { style.name.clone() };
            let label = SharedString::from(label);
            search_row(index, label.clone(), index == self.selected, cx)
                .on_click(cx.listener(move |dialog, _, window, cx| dialog.select(index, window, cx)))
                .child(div().min_w_0().truncate().child(label))
        });
        v_flex().id("styles").flex_1().min_h_0().overflow_y_scroll().children(rows.collect::<Vec<_>>())
    }

    fn form(&self, style: &CsvStyle, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let dialog = cx.entity();
        // Each control changes one part of the style.
        let change = move |change: &dyn Fn(&mut CsvStyle), cx: &mut App| {
            dialog.update(cx, |dialog, cx| {
                change(dialog.style());
                cx.notify();
            });
        };
        let quote = choice(
            tr!("Quotes"),
            CsvStyle::QUOTES,
            style.quote,
            |quote| if quote == '"' { tr!("Double quotes").into() } else { tr!("Single quotes").into() },
            {
                let change = change.clone();
                move |quote, _, cx| change(&|style| style.quote = quote, cx)
            },
        );
        let line_break = choice(
            tr!("End of a line"),
            LineBreak::ALL,
            style.line_break,
            |line_break| match line_break {
                LineBreak::Lf => tr!("LF, as on macOS and Linux").into(),
                LineBreak::CrLf => tr!("CRLF, as on Windows").into(),
            },
            {
                let change = change.clone();
                move |line_break, _, cx| change(&|style| style.line_break = line_break, cx)
            },
        );
        let charset = choice(tr!("Encoding"), Charset::ALL, style.charset, |charset| charset.label().into(), {
            let change = change.clone();
            move |charset, _, cx| change(&|style| style.charset = charset, cx)
        });
        let quote_all =
            Checkbox::new("quote-all").label(tr!("Around every value")).checked(style.quote_all).on_change({
                let change = change.clone();
                move |on, _, cx| change(&|style| style.quote_all = *on, cx)
            });
        let header = Checkbox::new("header")
            .label(tr!("First row has the names"))
            .checked(style.has_header)
            .on_change(move |on, _, cx| change(&|style| style.has_header = *on, cx));

        let short = |field: AnyElement| div().w(dp(120.)).child(field).into_any_element();
        let delimiter = Input::new(&self.delimiter).aria_label(tr!("Delimiter")).into_any_element();
        let null = Input::new(&self.null).aria_label(tr!("Text for NULL")).into_any_element();
        let beside = |field: AnyElement, hint: &'static str| {
            h_flex().gap(dp(10.)).child(short(field)).child(small_text(hint, colors.text_muted))
        };
        // The arrow keys in the field of the name move through the list.
        let name = div()
            .key_context(search_list::CONTEXT)
            .on_action(cx.listener(Self::on_key))
            .child(Input::new(&self.name).aria_label(tr!("Name")));
        let example = v_flex()
            .p(dp(10.))
            .rounded(dp(6.))
            .overflow_hidden()
            .bg(colors.island)
            .font_family(code_font(cx))
            .whitespace_nowrap()
            .children(example(style).lines().map(|line| spoken(line.to_owned())).collect::<Vec<_>>());
        v_flex()
            .gap(dp(8.))
            .child(row(tr!("Name"), name))
            .child(row(tr!("Delimiter"), beside(delimiter, tr!("\\t is a tab, and \\x1f a character by its number"))))
            .child(row(tr!("Quotes"), h_flex().gap(dp(12.)).child(quote).child(quote_all)))
            .child(row(tr!("Text for NULL"), beside(null, tr!("Can be empty. MySQL has \\N"))))
            .child(row(tr!("End of a line"), line_break))
            .child(row(tr!("Encoding"), charset))
            .child(row("", header))
            .child(example)
            .into_any_element()
    }
}

/// Some rows with all that can be different.
fn example(style: &CsvStyle) -> String {
    let rows = [
        [Some("id"), Some("name"), Some("note")],
        [Some("1"), Some("Kim, Ada"), None],
        [Some("2"), Some("O'Neil"), Some("a 5\" pipe")],
        [Some("3"), Some("Zoe"), Some("")],
    ];
    let rows = rows.iter().skip(usize::from(!style.has_header));
    rows.map(|row| style.line(row.iter().map(|cell| cell.map(str::to_owned)))).collect()
}

impl Render for CsvStylesDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let add = icon_button(IconName::Plus, tr!("New Format"), true, cx)
            .on_click(cx.listener(|dialog, _, window, cx| dialog.add(window, cx)));
        let remove = icon_button(IconName::Trash, tr!("Delete Format"), !self.styles.is_empty(), cx)
            .on_click(cx.listener(|dialog, _, window, cx| dialog.remove(window, cx)));
        let list = self.list(cx);
        let left = v_flex()
            .w(dp(200.))
            .h_full()
            .flex_none()
            .gap(dp(4.))
            .child(h_flex().gap(dp(4.)).child(add).child(remove))
            .child(list);
        let form = match self.styles.get(self.selected).cloned() {
            Some(style) => self.form(&style, cx),
            None => spoken(tr!(
                "Your own formats appear next to CSV and TSV when you export or copy rows, and among the delimiters \
                    when you import a file. Add one with +."
            ))
            .text_color(colors.text_muted)
            .into_any_element(),
        };
        let message = match (&self.error, self.problem()) {
            (Some(error), _) => Some(icon_label(IconName::CircleAlert, error.clone(), colors.danger)),
            (None, problem) => problem.map(|problem| icon_label(IconName::Info, problem, colors.text_muted)),
        };
        v_flex()
            .text_size(TEXT)
            .gap(dp(8.))
            .child(
                h_flex()
                    .items_stretch()
                    .h(dp(390.))
                    .gap(dp(16.))
                    .child(left)
                    .child(div().flex_1().min_w_0().child(form)),
            )
            // Always there, so that the dialog does not jump while somebody types.
            .child(div().h(dp(20.)).children(message))
    }
}
