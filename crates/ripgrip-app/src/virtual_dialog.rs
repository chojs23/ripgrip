//! Asks for something that only the user knows, and not the database: a foreign key, a column or a view.

use std::rc::Rc;

use gpui_kit::{
    App, Context, Div, Entity, Focusable as _, Rems, Subscription, Window,
    base::actions::Confirm,
    component::{
        WindowExt as _, h_flex,
        input::{InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{DataSource, DbObject, Engine, VirtualColumn, complete::Clause};
use ripgrip_sql::{expression_problem, split};

use crate::{
    editor::{Changed, ClauseField, FieldEvent, SqlEditor},
    language::{self, tr},
    source_dialog::row,
    theme::{TEXT, dp, palette},
    widgets::{ask_to_discard, dialog_footer, help, plain, small_text, text_field},
    workspace::Workspace,
};

/// The fields of such a dialog.
pub trait Form: Render + Sized {
    type Made;

    /// What the fields stand for, or what is wrong with them. `Err(None)` if one is empty and the others have no
    /// mistake.
    fn made(&self, cx: &App) -> Result<Self::Made, Option<String>>;

    /// Whether Escape would lose more than a few words.
    fn is_worth_asking(&self, _: &App) -> bool {
        false
    }
}

/// Hands over what the user has made. `false` if the dialog has to stay open.
type Done = Rc<dyn Fn(&mut Window, &mut App) -> bool>;

/// `on_ok` gets what the user has made.
pub fn open_form<F: Form>(
    title: String,
    width: Rems,
    form: Entity<F>,
    ok: &'static str,
    on_ok: impl Fn(F::Made, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let made = form.clone();
    let done: Done = Rc::new(move |window, cx| made.read(cx).made(cx).map(|made| on_ok(made, window, cx)).is_ok());
    window.open_dialog(cx, move |view, _, cx| {
        let (enter, escape) = (done.clone(), form.clone());
        plain(view, width, cx)
            .title(title.clone())
            .child(form.clone())
            .on_ok(move |_, window, cx| enter(window, cx))
            .on_cancel(move |_, window, cx| {
                let asks = escape.read(cx).is_worth_asking(cx);
                if asks {
                    ask_to_discard(window, cx);
                }
                !asks
            })
            .footer(footer(&form, ok, done.clone(), cx))
    });
}

fn footer<F: Form>(form: &Entity<F>, ok: &'static str, done: Done, cx: &App) -> Div {
    let made = form.read(cx).made(cx);
    let buttons = dialog_footer(ok, made.is_ok(), move |window, cx| {
        if done(window, cx) {
            window.close_dialog(cx);
        }
    });
    let problem = made.err().flatten().map(|problem| small_text(problem, palette(cx).warning).whitespace_normal());
    h_flex()
        .gap(dp(8.))
        .child(help(tr!("Only this app knows it. The database stays as it is."), cx))
        .child(div().flex_1().min_w_0().children(problem))
        .child(buttons)
}

fn name_field<F: Form>(name: &str, window: &mut Window, cx: &mut Context<F>) -> (Entity<InputState>, Subscription) {
    let field = cx.new(|cx| InputState::new(window, cx).default_value(name.to_owned()));
    let typed = cx.subscribe(&field, |_, _, event, cx| {
        if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    });
    let focus = field.focus_handle(cx);
    window.defer(cx, move |window, cx| focus.focus(window, cx));
    (field, typed)
}

fn typed(field: &Entity<InputState>, cx: &App) -> String {
    field.read(cx).value().trim().to_owned()
}

// ----------------------------------------------------------------------------
// Virtual columns
// ----------------------------------------------------------------------------

pub struct ColumnForm {
    engine: Engine,
    /// The other columns of the table, also the virtual ones.
    taken: Vec<String>,
    name: Entity<InputState>,
    expression: Entity<ClauseField>,
    _typed: [Subscription; 2],
}

impl ColumnForm {
    /// `old` is the column to change.
    pub fn new(
        source: &DataSource,
        table: &DbObject,
        old: Option<&VirtualColumn>,
        workspace: &Entity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let known = workspace.read(cx);
        let real = known.table(source.id, &table.schema, &table.name).into_iter().flat_map(|table| &table.columns);
        let others = known.virtual_columns(source.id, &table.schema, &table.name).iter();
        let others = others.map(|column| &column.name).filter(|name| old.is_none_or(|old| old.name != **name));
        let taken = real.map(|column| &column.name).chain(others).cloned().collect();

        let (old_name, text) = old.map(|old| (&*old.name, &*old.expression)).unwrap_or_default();
        let place = (source.id, source.engine, table.schema.as_str(), table.name.as_str());
        let hint = "price * quantity".to_owned();
        let expression = cx.new(|cx| ClauseField::new(Clause::Value, text, hint, place, workspace, window, cx));
        let changed = cx.subscribe_in(&expression, window, |form: &mut Self, _, event, window, cx| {
            if *event == FieldEvent::Applied && form.made(cx).is_ok() {
                window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
            }
            cx.notify();
        });
        let (name, named) = name_field(old_name, window, cx);
        Self { engine: source.engine, taken, name, expression, _typed: [named, changed] }
    }
}

impl Form for ColumnForm {
    type Made = VirtualColumn;

    fn made(&self, cx: &App) -> Result<VirtualColumn, Option<String>> {
        let (name, expression) = (typed(&self.name, cx), self.expression.read(cx).text(cx).trim().to_owned());
        if self.taken.iter().any(|taken| taken.eq_ignore_ascii_case(&name)) {
            return Err(Some(tr!("There already is a column with the name {name}", name)));
        }
        if name.is_empty() || expression.is_empty() {
            return Err(None);
        }
        match expression_problem(&expression, self.engine.dialect()) {
            None => Ok(VirtualColumn { name, expression }),
            Some(problem) => {
                Err(Some(tr!("The expression cannot be used: {problem}", problem = language::message(problem))))
            }
        }
    }
}

impl Render for ColumnForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let expression = div()
            .w_full()
            .px(dp(8.))
            .py(dp(4.))
            .rounded(dp(6.))
            .border_1()
            .border_color(palette(cx).border)
            .child(self.expression.clone());
        v_flex()
            .text_size(TEXT)
            .gap(dp(10.))
            .child(row(tr!("Name"), text_field(&self.name).aria_label(tr!("Name"))))
            .child(row(tr!("Expression"), expression))
    }
}

// ----------------------------------------------------------------------------
// Virtual views
// ----------------------------------------------------------------------------

pub struct ViewForm {
    engine: Engine,
    /// The other virtual views of the schema.
    taken: Vec<String>,
    name: Entity<InputState>,
    query: Entity<SqlEditor>,
    old_query: String,
    _typed: [Subscription; 2],
}

impl ViewForm {
    /// `old` is the name of the view to change.
    pub fn new(
        source: &DataSource,
        schema: &str,
        old: Option<&str>,
        workspace: &Entity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let known = workspace.read(cx);
        let views = known.state(source.id).and_then(|state| state.virtual_views.get(schema));
        let taken = views.into_iter().flatten().map(|(name, _)| name);
        let taken = taken.filter(|name| old != Some(name)).cloned().collect();
        let old_query = old.and_then(|name| known.virtual_view(source.id, schema, name)).unwrap_or_default().to_owned();
        let query = cx.new(|cx| {
            let editor = SqlEditor::new(old_query.clone(), source.id, source.engine, workspace, window, cx);
            let mut editor = editor.wrap_lines(window, cx);
            editor.set_schema(Some(schema), cx);
            editor
        });
        let written = cx.subscribe(&query, |_, _, _: &Changed, cx| cx.notify());
        let (name, named) = name_field(old.unwrap_or_default(), window, cx);
        Self { engine: source.engine, taken, name, query, old_query, _typed: [named, written] }
    }
}

impl Form for ViewForm {
    /// Its name and its query.
    type Made = (String, String);

    fn made(&self, cx: &App) -> Result<(String, String), Option<String>> {
        let (name, query) = (typed(&self.name, cx), self.query.read(cx).text(cx).trim().to_owned());
        if self.taken.contains(&name) {
            return Err(Some(tr!("There already is a virtual view with the name {name}", name)));
        }
        match split(&query, self.engine.dialect()).len() {
            0 => Err(None),
            1 if name.is_empty() => Err(None),
            1 => Ok((name, query)),
            _ => Err(Some(tr!("A virtual view has a single statement").into())),
        }
    }

    fn is_worth_asking(&self, cx: &App) -> bool {
        self.query.read(cx).text(cx).trim() != self.old_query.trim()
    }
}

impl Render for ViewForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = div()
            .h(dp(200.))
            .p(dp(6.))
            .rounded(dp(6.))
            .overflow_hidden()
            .border_1()
            .border_color(palette(cx).border)
            .child(self.query.clone());
        v_flex()
            .text_size(TEXT)
            .gap(dp(10.))
            .child(row(tr!("Name"), text_field(&self.name).aria_label(tr!("Name"))))
            .child(query)
    }
}
