//! Fills a table with made-up rows.

use gpui_kit::{
    App, Context, Div, Entity, Focusable as _, SharedString, Subscription, Window,
    assets::IconName,
    component::{
        h_flex,
        input::{InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{
    DataSource, DbObject, Language,
    generate::{Generation, Kind, MOST_ROWS},
};

use crate::{
    action::grouped,
    backend::{Command, Event, SessionHandle, Work},
    language::{self, tr},
    theme::{code_font, dp, palette},
    widgets::{choice, icon_label, small_text, spinner, spoken, text_field, with_help},
    work_dialog::{Done, Words, WorkDialog, WorkForm},
    workspace::Workspace,
};

/// So many rows are made to show what they look like.
const SHOWN_ROWS: usize = 3;

pub struct GenerateForm {
    source: DataSource,
    rows: Entity<InputState>,
    /// `None` until the table is known.
    generation: Option<Generation>,
    columns: Vec<ColumnFields>,
    /// The first rows.
    shown: Vec<Vec<Option<String>>>,
    error: Option<SharedString>,
    session: SessionHandle,
    _subscription: Subscription,
}

struct ColumnFields {
    options: Entity<InputState>,
    nulls: Entity<InputState>,
    _subscriptions: [Subscription; 2],
}

impl Drop for GenerateForm {
    fn drop(&mut self) {
        if self.generation.is_none() {
            self.session.cancel();
        }
    }
}

impl GenerateForm {
    /// `on_done` is called once the rows are in the table.
    pub fn open(
        table: DbObject,
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(Done, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let words = Words {
            title: tr!("Generate Test Data for {name}", name = table.name),
            button: tr!("Generate"),
            noun: "row",
            undone: tr!("Nothing was added."),
        };
        let backend = workspace.read(cx).backend.clone();
        let form = cx.new(|cx| {
            let session = backend.session(&source, window, cx, Self::on_event);
            session.send(Command::Learn(table));
            let rows = cx.new(|cx| InputState::new(window, cx).default_value("100"));
            Self {
                source,
                _subscription: Self::follow(&rows, cx),
                rows,
                generation: None,
                columns: Vec::new(),
                shown: Vec::new(),
                error: None,
                session,
            }
        });
        let focus = form.read(cx).rows.focus_handle(cx);
        WorkDialog::open(words, dp(940.), (form, Some(focus)), workspace, on_done, window, cx);
    }

    fn follow(input: &Entity<InputState>, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe(input, |form, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                form.update_rows(cx);
            }
        })
    }

    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        let Event::Learned(learned) = event else { return };
        match learned {
            Ok(model) => {
                // Only these two have made-up names.
                let language =
                    if language::current() == Language::Korean { Language::Korean } else { Language::English };
                let generation = Generation::new(*model, language);
                self.columns = generation
                    .fillings
                    .iter()
                    .map(|filling| {
                        let nulls = if filling.nulls == 0 { String::new() } else { filling.nulls.to_string() };
                        let options = cx.new(|cx| InputState::new(window, cx).default_value(filling.options.clone()));
                        let nulls = cx.new(|cx| InputState::new(window, cx).default_value(nulls).placeholder("0"));
                        let subscriptions = [Self::follow(&options, cx), Self::follow(&nulls, cx)];
                        ColumnFields { options, nulls, _subscriptions: subscriptions }
                    })
                    .collect();
                self.generation = Some(generation);
                self.update_rows(cx);
            }
            Err(error) => self.error = Some(language::message(&error.message).into_owned().into()),
        }
        cx.notify();
    }

    /// Takes over what is in the fields, and makes the first rows with it.
    fn update_rows(&mut self, cx: &mut Context<Self>) {
        let Some(generation) = &mut self.generation else { return };
        let number = |input: &Entity<InputState>, cx: &App| input.read(cx).value().trim().replace(',', "").parse().ok();
        for (filling, fields) in generation.fillings.iter_mut().zip(&self.columns) {
            filling.options = fields.options.read(cx).value().to_string();
            filling.nulls = number(&fields.nulls, cx).unwrap_or(0).min(100) as u8;
        }
        generation.rows = number(&self.rows, cx).unwrap_or(0);
        let shown = match generation.rows {
            1..=MOST_ROWS => {
                generation.preview(SHOWN_ROWS).map_err(|error| language::message(&error.message).into_owned())
            }
            _ => Err(tr!("Up to {count} rows can be added", count = grouped(MOST_ROWS as u64))),
        };
        (self.shown, self.error) = match shown {
            Ok(shown) => (shown, None),
            Err(error) => (Vec::new(), Some(error.into())),
        };
        cx.notify();
    }

    fn set_kind(&mut self, column: usize, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        let Some(generation) = &mut self.generation else { return };
        generation.fillings[column].kind = kind;
        let options = generation.model.options(column, kind);
        self.columns[column].options.update(cx, |input, cx| input.set_value(options, window, cx));
        self.update_rows(cx);
    }

    fn row(&self, generation: &Generation, column: usize, cx: &Context<Self>) -> Div {
        let colors = palette(cx);
        let (model, filling, fields) = (&generation.model, &generation.fillings[column], &self.columns[column]);
        let info = &model.table().columns[column];
        let is_null = model.is_null_by_default(column);
        let target: SharedString = model.target(column).unwrap_or_default().to_owned().into();
        let form = cx.entity();
        let kind = choice(
            tr!("Values of {column}", column = info.name),
            model.kinds(column),
            filling.kind,
            move |kind| match kind {
                Kind::Reference => tr!("From {table}", table = target).into(),
                Kind::Default if is_null => "NULL".into(),
                kind => kind_name(kind).into(),
            },
            move |kind, window, cx: &mut App| form.update(cx, |form, cx| form.set_kind(column, kind, window, cx)),
        );
        let options = filling
            .kind
            .has_options()
            .then(|| text_field(&fields.options).aria_label(tr!("Options of {column}", column = info.name)));
        let can_be_null = model.can_be_null(column) && filling.kind != Kind::Default;
        let nulls =
            can_be_null.then(|| text_field(&fields.nulls).aria_label(tr!("NULL in {column} (%)", column = info.name)));
        let shown = |value: &Option<String>| value.as_deref().unwrap_or("—").replace('\n', " ");
        let values: Vec<_> = self.shown.iter().map(|row| shown(&row[column])).collect();
        let values = if filling.kind == Kind::Default { String::new() } else { values.join(" · ") };
        cells([
            h_flex()
                .gap(dp(8.))
                .overflow_hidden()
                .whitespace_nowrap()
                .child(info.name.clone())
                .child(div().text_color(colors.text_faint).child(info.type_name.clone())),
            div().child(kind),
            div().children(options),
            div().children(nulls),
            div()
                .truncate()
                .font_family(code_font(cx))
                .text_color(colors.text_muted)
                .children((!values.is_empty()).then(|| spoken(values))),
        ])
    }

    fn table(&self, generation: &Generation, cx: &Context<Self>) -> Div {
        let muted = palette(cx).text_muted;
        let name = |text: &'static str| div().child(small_text(text, muted));
        let options = tr!("A range such as 1..100, or values with commas between them");
        let header = cells([
            name(tr!("Column")),
            name(tr!("Values")),
            div().child(with_help(small_text(tr!("Options"), muted), options, cx)),
            name("NULL %"),
            name(tr!("Preview")),
        ]);
        let columns = (0..self.columns.len()).filter(|&column| generation.model.can_fill(column));
        let rows = columns.map(|column| self.row(generation, column, cx));
        let rows = v_flex().id("columns").max_h(dp(420.)).overflow_y_scroll().p(dp(3.)).gap(dp(6.)).children(rows);
        v_flex().gap(dp(4.)).child(header.px(dp(3.))).child(rows)
    }
}

/// Puts the parts of a row below those of the others.
fn cells([column, kind, options, nulls, values]: [Div; 5]) -> Div {
    h_flex()
        .gap(dp(12.))
        .child(column.w(dp(210.)).flex_none())
        .child(kind.w(dp(150.)).flex_none())
        .child(options.w(dp(180.)).flex_none())
        .child(nulls.w(dp(56.)).flex_none())
        .child(values.flex_1().min_w_0())
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Default => tr!("Default"),
        // The name of the table is there instead.
        Kind::Reference => "",
        Kind::List => tr!("List"),
        Kind::Fixed => tr!("Fixed Value"),
        Kind::Count => tr!("Sequence"),
        Kind::Number => tr!("Number"),
        Kind::Boolean => tr!("True or False"),
        Kind::Date => tr!("Date"),
        Kind::Time => tr!("Time"),
        Kind::Uuid => "UUID",
        Kind::Json => "JSON",
        Kind::Binary => tr!("Binary"),
        Kind::FullName => tr!("Full Name"),
        Kind::FirstName => tr!("First Name"),
        Kind::LastName => tr!("Last Name"),
        Kind::Username => tr!("Username"),
        Kind::Email => tr!("Email"),
        Kind::Phone => tr!("Phone"),
        Kind::Company => tr!("Company"),
        Kind::Country => tr!("Country"),
        Kind::City => tr!("City"),
        Kind::Address => tr!("Address"),
        Kind::Postcode => tr!("Postal Code"),
        Kind::Url => "URL",
        Kind::Title => tr!("Title"),
        Kind::Sentence => tr!("Sentence"),
        Kind::Code => tr!("Code"),
    }
}

impl WorkForm for GenerateForm {
    fn work(&self, _: &App) -> Option<(DataSource, Work)> {
        let generation = self.generation.as_ref().filter(|_| self.error.is_none())?;
        Some((self.source.clone(), Work::Generate(generation.clone())))
    }
}

impl Render for GenerateForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let content = self.generation.as_ref().map(|generation| {
            let form = cx.entity();
            let language = choice(
                tr!("Language"),
                [Language::English, Language::Korean],
                generation.language,
                |language| if language == Language::Korean { "한국어".into() } else { "English".into() },
                move |language, _, cx: &mut App| {
                    form.update(cx, |form, cx| {
                        if let Some(generation) = &mut form.generation {
                            generation.language = language;
                        }
                        form.update_rows(cx);
                    });
                },
            );
            let rows = text_field(&self.rows).aria_label(tr!("Rows"));
            let fields = h_flex()
                .gap(dp(8.))
                .child(tr!("Rows"))
                .child(div().w(dp(110.)).child(rows))
                .child(div().ml(dp(16.)).child(tr!("Language")))
                .child(language);
            v_flex().gap(dp(14.)).child(fields).child(self.table(generation, cx))
        });
        let is_loading = self.generation.is_none() && self.error.is_none();
        let error = self.error.clone().map(|error| icon_label(IconName::CircleAlert, error, colors.danger));
        v_flex().gap(dp(12.)).children(is_loading.then(|| spinner(cx))).children(content).children(error)
    }
}
