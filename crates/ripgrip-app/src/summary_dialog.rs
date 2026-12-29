//! Shows what the values of a column are like: how many are missing, how they are spread and which ones come up
//! most.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Context, Div, Entity, Role, SharedString, Window,
    base::TestSupportExt as _,
    component::{WindowExt as _, button::Button, h_flex, tooltip::Tooltip, v_flex},
    div,
    prelude::*,
    relative,
};
use ripgrip_db::{
    Column, DataSource, Value, edit,
    summary::{Bar, Details, MOST_ROWS, Subject, Summary},
};

use crate::{
    action::grouped,
    backend::{Backend, Command, Event, SessionHandle},
    concerns::agree,
    grid,
    language::{self, counted, tr},
    settings::settings,
    theme::{SMALL_TEXT, TEXT, code_font, code_text, dp, palette},
    widgets::{dialog_button, error_bar, plain, small_text, speaks, spinner, text_button},
};

type Choose = Rc<dyn Fn(&Value, &mut Window, &mut App)>;

/// The column as the grid shows it.
pub struct Summarized {
    pub column: Column,
    /// Its numbers are names, such as those of customers. Nobody reads them as an amount.
    pub is_name: bool,
    /// Shows only the rows with this value. `None` if nothing can look for them.
    pub choose: Option<Choose>,
}

pub struct SummaryDialog {
    of: Summarized,
    /// `None` for rows that are already here.
    asked: Option<Asked>,
    /// `None` until the server has answered.
    summary: Option<Result<Summary, String>>,
    /// There are more rows than the grid has loaded.
    is_page: bool,
}

struct Asked {
    source: DataSource,
    subject: Subject,
    session: SessionHandle,
}

impl Drop for SummaryDialog {
    /// The server would go on reading a large table for nobody.
    fn drop(&mut self) {
        if let Some(asked) = self.asked.as_ref().filter(|_| self.summary.is_none()) {
            asked.session.cancel();
        }
    }
}

impl SummaryDialog {
    /// For the loaded rows of a grid.
    pub fn of_rows(of: Summarized, summary: Summary, is_page: bool, window: &mut Window, cx: &mut App) {
        let dialog = cx.new(|_| Self { of, asked: None, summary: Some(Ok(summary)), is_page });
        Self::open(dialog, window, cx);
    }

    /// Asks the server. This takes a session of its own, so the rows in the tab can go on loading.
    pub fn of_table(
        of: Summarized,
        subject: Subject,
        source: &DataSource,
        backend: &Backend,
        window: &mut Window,
        cx: &mut App,
    ) {
        let dialog = cx.new(|cx| {
            let session = backend.session(source, window, cx, Self::on_event);
            let asked = Asked { source: source.clone(), subject, session };
            let mut dialog = Self { of, asked: Some(asked), summary: None, is_page: false };
            dialog.ask(cx);
            dialog
        });
        Self::open(dialog, window, cx);
    }

    fn open(dialog: Entity<Self>, window: &mut Window, cx: &mut App) {
        let title = tr!("Summary of {column}", column = dialog.read(cx).of.column.name);
        window.open_dialog(cx, move |view, _, cx| {
            plain(view, dp(460.), cx)
                .title(title.clone())
                .child(dialog.clone())
                .on_ok(|_, _, _| true)
                .footer(Self::footer(&dialog, cx))
        });
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        if let Some(Asked { subject, session, .. }) = &self.asked {
            session.send(Command::Summarize(subject.clone()));
            self.summary = None;
            cx.notify();
        }
    }

    /// The first rows were not enough. This runs the filter of the table once more.
    fn read_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Asked { source, subject, .. }) = &self.asked else { return };
        let query = edit::table_query(source.engine, &subject.schema, &subject.table, &subject.filter, "");
        let source = source.clone();
        agree(self, &[query], &source, window, cx, |dialog, _, cx| {
            if let Some(asked) = &mut dialog.asked {
                asked.subject.reads_all = true;
            }
            dialog.ask(cx);
        });
    }

    fn on_event(&mut self, event: Event, _: &mut Window, cx: &mut Context<Self>) {
        if let Event::Summarized(result) = event {
            self.summary = Some(result.map_err(|error| error.message));
            cx.notify();
        }
    }

    fn footer(dialog: &Entity<Self>, cx: &App) -> Div {
        let (this, colors) = (dialog.read(cx), palette(cx));
        let is_part = matches!(&this.summary, Some(Ok(summary)) if summary.is_part);
        let note = match is_part {
            true => Some(tr!("First {count} rows", count = grouped(MOST_ROWS))),
            false => this.is_page.then(|| tr!("Loaded rows only").into()),
        };
        let reader = dialog.clone();
        let read_all = is_part.then(|| {
            text_button("read-all", tr!("Read All Rows"), colors.link)
                .text_size(SMALL_TEXT)
                .on_click(move |_, window, cx| reader.update(cx, |dialog, cx| dialog.read_all(window, cx)))
        });
        let close = dialog_button(Button::new("close").label(tr!("Close")), |window, cx| window.close_dialog(cx));
        h_flex()
            .gap(dp(8.))
            .children(note.map(|note| small_text(note, colors.text_muted)))
            .children(read_all)
            .child(div().flex_1())
            .child(close)
    }

    fn text(&self, value: &Value, cx: &App) -> SharedString {
        grid::text_of(value, self.of.column.kind, self.of.is_name, settings(cx).display)
    }

    fn facts(&self, summary: &Summary, cx: &App) -> Div {
        let Summary { rows, nulls, different, .. } = *summary;
        let part = |count: u64, of: u64| format!("{} ({})", grouped(count), share(count, of)).into();
        let mut facts: Vec<(&'static str, SharedString)> = vec![(tr!("Rows"), grouped(rows).into())];
        if rows > 0 {
            facts.push(("NULL", part(nulls, rows)));
        }
        if summary.values() > 0 {
            facts.push((tr!("Different Values"), grouped(different).into()));
        }
        match &summary.details {
            Details::Numbers { min, max, average } => {
                facts.extend([(tr!("Minimum"), self.text(min, cx)), (tr!("Maximum"), self.text(max, cx))]);
                let average = average.clone().map(|average| self.text(&Value::Number(average), cx));
                // Nobody wants the average of all customers.
                facts.extend(average.filter(|_| !self.of.is_name).map(|average| (tr!("Average"), average)));
            }
            Details::Times { min, max } => {
                facts.extend([(tr!("Minimum"), self.text(min, cx)), (tr!("Maximum"), self.text(max, cx))]);
            }
            Details::Texts { shortest, longest, empty } => {
                if *empty > 0 {
                    facts.push((tr!("Empty"), part(*empty, rows)));
                }
                let [shortest, longest] = [*shortest, *longest].map(grouped);
                let length = if shortest == longest { shortest } else { format!("{shortest} – {longest}") };
                facts.push((tr!("Length"), length.into()));
            }
            Details::Other => {}
        }
        let colors = palette(cx);
        v_flex().gap(dp(4.)).children(facts.into_iter().map(|(name, value)| {
            speaks(h_flex().id(name), format!("{name}: {value}"))
                .test_support()
                .gap(dp(12.))
                .child(div().w(dp(136.)).flex_none().text_color(colors.text_muted).child(name))
                .child(div().flex_1().min_w_0().truncate().child(value))
        }))
    }

    /// The bars next to each other, from the smallest values to the largest.
    fn spread(&self, bars: &[Bar], cx: &App) -> Div {
        let colors = palette(cx);
        let most = bars.iter().map(|bar| bar.count).max().unwrap_or_default().max(1);
        let columns = bars.iter().enumerate().map(|(index, bar)| {
            let text: SharedString =
                format!("{} – {}: {}", bar.low, bar.high, counted(grouped(bar.count), "row")).into();
            // Next to a large one, a single row would not be there at all.
            let is_there = bar.count > 0;
            let height = relative(bar.count as f32 / most as f32);
            let mark = div().w_full().h(height).rounded_t(dp(2.)).bg(colors.accent);
            speaks(div().id(("bar", index)), text.clone())
                .test_support()
                .h_full()
                .flex_1()
                .flex()
                .items_end()
                .hover(|style| style.bg(colors.hover))
                .when(is_there, |column| column.child(mark.min_h(dp(2.))))
                .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
        });
        let ends = [bars.first().map(|bar| bar.low.clone()), bars.last().map(|bar| bar.high.clone())];
        let ends = ends.map(|end| small_text(end.unwrap_or_default(), colors.text_muted));
        v_flex()
            .gap(dp(4.))
            .child(
                h_flex().h(dp(96.)).items_end().gap(dp(2.)).border_b_1().border_color(colors.border).children(columns),
            )
            .child(h_flex().justify_between().children(ends))
    }

    fn top(&self, summary: &Summary, cx: &App) -> Div {
        v_flex().children(
            summary.top.iter().enumerate().map(|(index, (value, count))| self.row(index, value, *count, summary, cx)),
        )
    }

    fn row(&self, index: usize, value: &Value, count: u64, summary: &Summary, cx: &App) -> AnyElement {
        let colors = palette(cx);
        let is_empty = *value == Value::Text(String::new());
        let text = if is_empty { tr!("Empty").into() } else { self.text(value, cx) };
        // The first one is the longest.
        let most = summary.top.first().map_or(1, |(_, count)| *count).max(1);
        let share = share(count, summary.rows);
        let bar = div().h(dp(8.)).w(relative(count as f32 / most as f32)).min_w(dp(2.)).rounded_r(dp(2.));
        let number = |text: String, width: f32| {
            h_flex().w(dp(width)).flex_none().justify_end().child(small_text(text, colors.text_muted))
        };
        let choose = self.of.choose.clone();
        let value = value.clone();
        h_flex()
            .id(("value", index))
            .role(if choose.is_some() { Role::Button } else { Role::ListItem })
            .aria_label(format!("{text}: {} ({share})", grouped(count)))
            .test_support()
            .h(dp(24.))
            .px(dp(4.))
            .gap(dp(8.))
            .rounded(dp(4.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(code_font(cx))
                    .text_size(code_text(cx))
                    .text_color(if is_empty { colors.text_faint } else { colors.text })
                    .child(text),
            )
            .child(div().w(dp(120.)).flex_none().child(bar.bg(colors.accent)))
            .child(number(grouped(count), 64.))
            .child(number(share, 48.))
            .when_some(choose, |row, choose| {
                row.cursor_pointer().hover(|style| style.bg(colors.hover)).on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    choose(&value, window, cx);
                })
            })
            .into_any_element()
    }
}

impl Render for SummaryDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let filter = self.asked.as_ref().map(|asked| asked.subject.filter.trim()).filter(|filter| !filter.is_empty());
        let filter = filter.map(|filter| {
            let filter = SharedString::from(format!("WHERE {}", filter.replace('\n', " ")));
            div()
                .truncate()
                .font_family(code_font(cx))
                .text_size(code_text(cx))
                .text_color(colors.text_muted)
                .child(filter)
        });
        let part = |name: &'static str, content: Div| {
            v_flex().gap(dp(6.)).child(small_text(name, colors.text_muted)).child(content)
        };
        let body = v_flex().text_size(TEXT).gap(dp(16.)).min_h(dp(120.)).children(filter);
        match &self.summary {
            None => body.child(h_flex().flex_1().justify_center().child(spinner(cx))),
            Some(Err(error)) => body.child(error_bar(language::message(error).into_owned(), cx)),
            Some(Ok(summary)) => body
                .child(self.facts(summary, cx))
                .when(!summary.bars.is_empty(), |body| {
                    body.child(part(tr!("Distribution"), self.spread(&summary.bars, cx)))
                })
                .when(!summary.top.is_empty(), |body| {
                    body.child(part(tr!("Most Frequent Values"), self.top(summary, cx)))
                }),
        }
    }
}

/// `33.3%`. Only nothing is 0%, and only everything is 100%.
fn share(count: u64, of: u64) -> String {
    let tenths = (count as f64 / of.max(1) as f64 * 1000.).round() as u64;
    match tenths {
        0 if count > 0 => format!("<{}%", language::tenths(0.1)),
        1000.. if count < of => format!(">{}%", language::tenths(99.9)),
        _ if tenths.is_multiple_of(10) => format!("{}%", tenths / 10),
        _ => format!("{}%", language::tenths(tenths as f64 / 10.)),
    }
}
