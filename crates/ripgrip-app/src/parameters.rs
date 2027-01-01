//! Asks for the values of the parameters in a query.

use std::{collections::HashMap, rc::Rc};

use gpui_kit::{
    App, Context, Entity, Focusable as _, Subscription, Window,
    component::{
        WindowExt as _,
        checkbox::Checkbox,
        h_flex,
        input::{InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{DataSource, Engine, Value, edit};
use ripgrip_sql::{Bound, Parameter, Place, parameters};

use crate::{
    editor::SqlEditor,
    language::tr,
    settings::settings,
    theme::{TEXT, code_font, dp, palette},
    widgets::{dialog_footer, plain, text_field},
    workspace::Workspace,
};

/// What the user has typed for a parameter.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    text: String,
    /// The text is an expression, such as `now()`, and not a plain value.
    is_sql: bool,
}

impl Answer {
    /// Numbers and words like `NULL` go into the query as they are, and the rest as text.
    fn to_sql(&self, engine: Engine) -> String {
        let text = self.text.trim();
        let words: &[&str] = if engine == Engine::SqlServer { &["NULL"] } else { &["NULL", "TRUE", "FALSE"] };
        let is_word = words.iter().any(|word| word.eq_ignore_ascii_case(text));
        match self.is_sql || is_word {
            true => text.to_owned(),
            // As a number, `010` and `+82` would lose what they start with.
            false if starts_like_a_code(text) => edit::literal(engine, &Value::Text(self.text.clone())),
            false => edit::literal(engine, &Value::Number(self.text.clone())),
        }
    }

    /// As a part of a text or a quoted name that ends with this sign.
    fn within(&self, quote: char, engine: Engine) -> String {
        // Postgres reads everything between two `$$` as it is.
        if quote == '$' {
            return self.text.clone();
        }
        let has_escapes = match engine {
            Engine::Mysql => matches!(quote, '\'' | '"'),
            Engine::Redshift => quote == '\'',
            Engine::ClickHouse => true,
            _ => false,
        };
        let text = if has_escapes { self.text.replace('\\', "\\\\") } else { self.text.clone() };
        text.replace(quote, &format!("{quote}{quote}"))
    }
}

fn starts_like_a_code(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text).as_bytes();
    digits.starts_with(b"+") || digits.starts_with(b"0") && digits.get(1).is_some_and(u8::is_ascii_digit)
}

/// The last answers by the name of the parameter. They are only kept while the tab is
/// open.
pub type Answers = HashMap<String, Answer>;

/// Receives the statements with their values, and the answers to keep.
pub type OnBound = Rc<dyn Fn(Vec<Bound>, Answers, &mut Window, &mut App)>;

struct Statement {
    sql: String,
    /// With the key of the field that has the value.
    parameters: Vec<(Parameter, String)>,
}

impl Statement {
    fn bind(&self, answers: &Answers, engine: Engine) -> Bound {
        let value = |(parameter, key): &(Parameter, String)| {
            let value = match parameter.place {
                Place::Alone => answers[key].to_sql(engine),
                Place::Quoted(quote) => answers[key].within(quote, engine),
                Place::Name => answers[key].text.trim().to_owned(),
            };
            (parameter.clone(), value)
        };
        let (parameters, values): (Vec<_>, Vec<_>) = self.parameters.iter().map(value).unzip();
        Bound::new(&self.sql, &parameters, &values)
    }
}

pub struct ParameterDialog {
    engine: Engine,
    statements: Vec<Statement>,
    fields: Vec<Field>,
    preview: Entity<SqlEditor>,
    on_bound: OnBound,
    _subscriptions: Vec<Subscription>,
}

struct Field {
    key: String,
    input: Entity<InputState>,
    is_sql: bool,
}

impl ParameterDialog {
    /// Continues at once if the statements have no parameters.
    pub fn open(
        statements: Vec<String>,
        mut answers: Answers,
        source: &DataSource,
        workspace: &Entity<Workspace>,
        on_bound: OnBound,
        window: &mut Window,
        cx: &mut App,
    ) {
        let engine = source.engine;
        let rules = settings(cx).parameters.clone();
        let styles = rules.styles();
        let mut anonymous = 0;
        let mut key = |parameter: &Parameter| {
            if !parameter.is_anonymous() {
                return parameter.name.clone();
            }
            anonymous += 1;
            format!("? {anonymous}")
        };
        let statements = statements.into_iter().map(|sql| {
            let found = if rules.ask { parameters(&sql, engine.dialect(), &styles) } else { Vec::new() };
            let parameters = found.into_iter().map(|p| (p.clone(), key(&p))).collect();
            Statement { sql, parameters }
        });
        let statements: Vec<Statement> = statements.collect();
        let mut keys: Vec<String> = Vec::new();
        for (_, key) in statements.iter().flat_map(|statement| &statement.parameters) {
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
        if keys.is_empty() {
            let bound = statements.iter().map(|statement| statement.bind(&answers, engine)).collect();
            return on_bound(bound, answers, window, cx);
        }

        let dialog = cx.new(|cx| {
            let fields = keys.into_iter().map(|key| {
                let Answer { text, is_sql } = answers.remove(&key).unwrap_or_default();
                let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
                Field { key, input, is_sql }
            });
            let fields: Vec<Field> = fields.collect();
            let subscriptions = fields.iter().map(|field| {
                cx.subscribe_in(&field.input, window, |dialog: &mut Self, _, event, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        dialog.show_preview(window, cx);
                    }
                })
            });
            let mut dialog = Self {
                engine,
                statements,
                _subscriptions: subscriptions.collect(),
                fields,
                preview: cx
                    .new(|cx| SqlEditor::viewer(source.id, engine, workspace, window, cx).wrap_lines(window, cx)),
                on_bound,
            };
            dialog.show_preview(window, cx);
            dialog
        });
        let first = dialog.read(cx).fields[0].input.clone();
        window.defer(cx, move |window, cx| {
            first.focus_handle(cx).focus(window, cx);
            first.update(cx, |input, cx| input.set_selected_range(0..input.value().len(), cx));
        });
        window.open_dialog(cx, move |view, _, cx| {
            let (enter, click) = (dialog.clone(), dialog.clone());
            plain(view, dp(560.), cx)
                .title(tr!("Parameters"))
                .child(dialog.clone())
                .on_ok(move |_, window, cx| {
                    Self::confirm(&enter, window, cx);
                    true
                })
                .footer(dialog_footer(tr!("Run"), true, move |window, cx| {
                    window.close_dialog(cx);
                    Self::confirm(&click, window, cx);
                }))
        });
    }

    fn answers(&self, cx: &App) -> Answers {
        let answer = |field: &Field| Answer { text: field.input.read(cx).value().to_string(), is_sql: field.is_sql };
        self.fields.iter().map(|field| (field.key.clone(), answer(field))).collect()
    }

    fn bound(&self, cx: &App) -> Vec<Bound> {
        let answers = self.answers(cx);
        self.statements.iter().map(|statement| statement.bind(&answers, self.engine)).collect()
    }

    fn confirm(dialog: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let this = dialog.read(cx);
        let (bound, answers, on_bound) = (this.bound(cx), this.answers(cx), this.on_bound.clone());
        on_bound(bound, answers, window, cx);
    }

    /// Shows what will run, as the rules for values are not obvious.
    fn show_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sql = self.bound(cx).into_iter().map(|bound| bound.sql).collect::<Vec<_>>().join(";\n\n");
        self.preview.update(cx, |preview, cx| preview.set_text(sql, window, cx));
        cx.notify();
    }
}

impl Render for ParameterDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let rows = self.fields.iter().enumerate().map(|(index, field)| {
            let toggle = cx.listener(move |dialog, is_sql: &bool, window, cx| {
                dialog.fields[index].is_sql = *is_sql;
                dialog.show_preview(window, cx);
            });
            h_flex()
                .gap(dp(12.))
                .child(div().w(dp(110.)).flex_none().truncate().font_family(code_font(cx)).child(field.key.clone()))
                .child(div().flex_1().min_w_0().child(text_field(&field.input).aria_label(field.key.clone())))
                .child(Checkbox::new(("sql", index)).label("SQL").checked(field.is_sql).on_change(toggle))
        });
        let rows = v_flex().id("parameters").max_h(dp(280.)).overflow_y_scroll().p(dp(3.)).gap(dp(8.)).children(rows);
        let preview =
            div().h(dp(150.)).rounded(dp(6.)).overflow_hidden().bg(colors.surface).child(self.preview.clone());
        v_flex().text_size(TEXT).gap(dp(12.)).child(rows).child(preview)
    }
}
