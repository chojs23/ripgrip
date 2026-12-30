//! Shows the rows of a grid as a chart.
//!
//! There is no pie chart. Bars that start at the same line are easier to compare.

mod frame;
mod names;
mod picture;
mod plot;

use std::{path::PathBuf, rc::Rc};

use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Div, Entity, EventEmitter, Font, FontWeight, Hsla, Image, ImageFormat,
    Rems, SharedString, TextRun, UniformListScrollHandle, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{Sizable as _, Size, button::Button, h_flex, menu::PopupMenuItem, v_flex},
    div,
    prelude::*,
    px,
};
use ripgrip_db::{
    Value, ValueKind,
    chart::{Chart, Colors, Combine, Group, Kind, MAX_SERIES, Options, Panel, Role, Series, Sheet, Title, Words},
};

use crate::{
    action::{Status, grouped},
    dump_dialog::file_name,
    files::choose_new_file,
    grid::{Grid, GridModel as _},
    language::{self, counted, tr},
    table_data::TableData,
    theme::{Palette, SMALL_TEXT, TEXT_FONT, TOOLBAR_HEIGHT, dp, palette},
    widgets::{choice_from, icon_button, long_menu, opens_menu, small_text, toggle_button, toolbar_separator},
};
use frame::Style;
pub use frame::{DOT, MANY_POINTS, SMALL_DOT, SMALL_DOT_OPACITY};
use picture::Weight;
use plot::ChartPlot;

/// Longer names of columns do not fit into the buttons.
const BUTTON_LENGTH: usize = 24;
const MIN_PLOT_HEIGHT: Rems = dp(100.);
const NOTE_GAP: &str = " · ";
/// Longer names of files are not possible everywhere.
const FILE_NAME_LENGTH: usize = 80;

pub struct ChartView {
    grid: Entity<Grid<TableData>>,
    shown: Option<ShownChart>,
    /// What the values of each column are good for.
    roles: Vec<Role>,
    colors: Colors,
    chart: Result<Rc<Chart>, SharedString>,
    /// What the chart leaves out.
    note: SharedString,
    scroll: UniformListScrollHandle,
}

/// What there is to say about a picture, once it is done.
impl EventEmitter<Status> for ChartView {}

#[derive(Clone, Copy, PartialEq)]
enum PictureFormat {
    Png,
    Svg,
}

/// What the user has chosen, and the columns that this is about.
#[derive(Clone)]
pub struct ShownChart {
    columns: Vec<(String, ValueKind)>,
    options: Options,
    /// What the columns were good for when the app made a guess. Other rows can need another
    /// guess, until the user has chosen something.
    guess: Option<Vec<Role>>,
}

impl ChartView {
    pub fn new(grid: Entity<Grid<TableData>>) -> Self {
        Self {
            grid,
            shown: None,
            roles: Vec::new(),
            colors: Colors::default(),
            chart: Err(SharedString::default()),
            note: SharedString::default(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    pub fn shown(&self) -> Option<&ShownChart> {
        self.shown.as_ref()
    }

    /// Whether the chart is about the same columns.
    pub fn fits(&self, chart: &ShownChart, cx: &App) -> bool {
        chart.columns == columns_of(self.grid.read(cx).model(cx))
    }

    pub fn show(&mut self, chart: ShownChart) {
        self.shown = Some(chart);
    }

    /// Draws the rows that the grid has now. Another query gets another chart.
    pub fn follow(&mut self, cx: &mut Context<Self>) {
        let data = self.grid.read(cx).model(cx);
        let rows: Vec<&[Value]> = data.shown_rows().collect();
        let count = rows.len();
        let sheet = Sheet::new(data.columns(), rows);
        let columns = columns_of(data);
        let is_outdated = |shown: &ShownChart| {
            shown.columns != columns || shown.guess.as_ref().is_some_and(|roles| *roles != sheet.roles)
        };
        if self.shown.as_ref().is_none_or(is_outdated) {
            // Without rows, there is nothing to base a guess on. The next rows get another one.
            let roles = if count > 0 { sheet.roles.clone() } else { Vec::new() };
            self.shown = Some(ShownChart { columns, options: sheet.guess(), guess: Some(roles) });
            self.colors = Colors::default();
        }
        let Some(ShownChart { options, .. }) = &self.shown else { return };
        let (rows, others) = (language::message("Rows"), language::message("Others"));
        let words = Words { rows: &rows, others: &others, title: &title };
        let chart = sheet.draw(options, &mut self.colors, &words).map(Rc::new);

        let mut notes = Vec::new();
        if let Some(left_out) = chart.as_ref().ok().map(|chart| chart.left_out).filter(|count| *count > 0) {
            notes.push(tr!("{name} without X", name = counted(left_out, "row")));
        }
        notes.extend(loaded_rows(data));
        self.note = notes.join(NOTE_GAP).into();
        self.roles = sheet.roles;
        self.chart = chart.map_err(|reason| language::message(&reason).into_owned().into());
        cx.notify();
    }

    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Options)) {
        let Some(shown) = &mut self.shown else { return };
        let split = shown.options.split;
        change(&mut shown.options);
        shown.guess = None;
        // Points have fewer colours than lines, and other groups have nothing to keep.
        if shown.options.split != split || shown.options.kind == Kind::Points {
            self.colors = Colors::default();
        }
        self.follow(cx);
    }

    // ------------------------------------------------------------------------
    // Pictures
    // ------------------------------------------------------------------------

    /// The chart as it is now, and its title.
    fn draw_picture(&self, window: &Window) -> Option<(String, String)> {
        let (chart, shown) = (self.chart.as_ref().ok()?, self.shown.as_ref()?);
        let mut measure = |text: &str, size: f32, weight: Weight| {
            let weight = if weight == Weight::Bold { FontWeight::SEMIBOLD } else { FontWeight::NORMAL };
            let font = Font { weight, ..gpui_kit::font(TEXT_FONT) };
            let (len, color) = (text.len(), gpui_kit::black());
            let run = TextRun { len, font, color, background_color: None, underline: None, strikethrough: None };
            window.text_system().layout_line(text, px(size), &[run], None).width.as_f32()
        };
        let svg = picture::to_svg(chart, Style::of(&shown.options), &self.note, &mut measure);
        Some((svg, chart.panels[0].title.clone()))
    }

    fn save_picture(&mut self, format: PictureFormat, window: &mut Window, cx: &mut Context<Self>) {
        // The rows can change while the dialog is open.
        let Some((svg, title)) = self.draw_picture(window) else { return };
        let extension = if format == PictureFormat::Png { "png" } else { "svg" };
        let title: String = title.chars().take(FILE_NAME_LENGTH).collect();
        choose_new_file(&format!("{title}.{extension}"), window, cx, move |_, path, _, cx| {
            Self::write_picture(svg, format, path, cx);
        });
    }

    fn write_picture(svg: String, format: PictureFormat, path: PathBuf, cx: &mut Context<Self>) {
        let name = file_name(&path);
        let written = cx.background_spawn(async move {
            let bytes = match format {
                PictureFormat::Png => picture::to_png(&svg)?,
                PictureFormat::Svg => svg.into_bytes(),
            };
            std::fs::write(&path, bytes).map_err(|error| error.to_string())
        });
        cx.spawn(async move |view, cx| {
            let status = match written.await {
                Ok(()) => Status { text: tr!("Chart written to {name}", name), is_error: false },
                Err(error) => Status { text: format!("{name}: {error}"), is_error: true },
            };
            let _ = view.update(cx, |_, cx| cx.emit(status));
        })
        .detach();
    }

    fn copy_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((svg, _)) = self.draw_picture(window) else { return };
        let picture = cx.background_spawn(async move { picture::to_png(&svg) });
        cx.spawn(async move |view, cx| {
            let picture = picture.await;
            let _ = view.update(cx, |_, cx| match picture {
                Ok(bytes) => {
                    cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, bytes)));
                    cx.emit(Status { text: tr!("Chart copied as a picture").into(), is_error: false });
                }
                Err(text) => cx.emit(Status { text, is_error: true }),
            });
        })
        .detach();
    }

    fn picture_button(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        // On Linux, the library can only copy text.
        let can_copy = cfg!(not(target_os = "linux"));
        let label = if can_copy { tr!("Save or Copy Picture") } else { tr!("Save Picture") };
        let button = icon_button(IconName::Download, label, self.chart.is_ok(), cx);
        let view = cx.weak_entity();
        opens_menu(button, move |menu, _, _| {
            let item = |label: &'static str, run: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                let view = view.clone();
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = view.update(cx, |view, cx| run(view, window, cx));
                })
            };
            let menu = menu
                .item(item(tr!("Save as PNG…"), |view, window, cx| view.save_picture(PictureFormat::Png, window, cx)))
                .item(item(tr!("Save as SVG…"), |view, window, cx| {
                    view.save_picture(PictureFormat::Svg, window, cx)
                }));
            menu.when(can_copy, |menu| menu.separator().item(item(tr!("Copy Picture"), Self::copy_picture)))
        })
    }

    // ------------------------------------------------------------------------
    // What to draw
    // ------------------------------------------------------------------------

    fn controls(&self, options: &Options, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let role = options.x.map_or(Role::Number, |column| self.roles[column]);
        let kinds = [
            (Kind::Bars, IconName::ChartColumn, tr!("Bars")),
            (Kind::Line, IconName::ChartLine, tr!("Line")),
            (Kind::Points, IconName::ChartScatter, tr!("Points")),
        ];
        let kinds = kinds.map(|(kind, icon, label)| {
            let button = toggle_button(icon, label, options.kind == kind, cx);
            button.on_click(cx.listener(move |view, _, _, cx| view.change(cx, |options| options.kind = kind)))
        });
        let is_points = options.kind == Kind::Points;
        let has_groups = !is_points && Group::all_for(role).len() > 1;
        let has_values = !is_points && !options.y.is_empty();
        let can_separate = options.y.len() > 1 && options.split.is_none();
        let separate = toggle_button(IconName::Rows2, tr!("Separate Charts"), options.separate, cx)
            .on_click(cx.listener(|view, _, _, cx| view.change(cx, |options| options.separate ^= true)));
        // They stay together where the row is too narrow for all of them.
        let named = |name: &'static str, button: AnyElement| {
            let name = div().ml(dp(6.)).text_color(colors.text_muted).child(name);
            h_flex().flex_none().gap(dp(4.)).child(name).child(button)
        };

        h_flex()
            .w_full()
            .min_h(TOOLBAR_HEIGHT)
            .flex_none()
            .flex_wrap()
            .px(dp(8.))
            .py(dp(4.))
            .gap(dp(4.))
            .border_b_1()
            .border_color(colors.border)
            .text_size(SMALL_TEXT)
            .children(kinds)
            .child(toolbar_separator(cx))
            .child(named("X", self.x_button(options, cx)))
            .when(has_groups, |bar| bar.child(self.group_button(role, options, cx)))
            .child(named("Y", self.y_button(options, cx).into_any_element()))
            .when(has_values, |bar| bar.child(self.combine_button(options, cx)))
            .child(named(tr!("Split by"), self.split_button(options, cx)))
            .when(can_separate, |bar| bar.child(separate))
            .child(
                h_flex()
                    .flex_none()
                    .ml_auto()
                    .gap(dp(4.))
                    .child(small_text(self.note.clone(), colors.text_muted))
                    .child(self.picture_button(cx)),
            )
    }

    /// The columns to choose from.
    fn names(&self) -> Vec<SharedString> {
        let columns = self.shown.iter().flat_map(|shown| &shown.columns);
        columns.map(|(name, _)| shorten(name)).collect()
    }

    fn x_button(&self, options: &Options, cx: &Context<Self>) -> AnyElement {
        let names = self.names();
        let label =
            move |column: Option<usize>| column.map_or(tr!("Row number").into(), |column| names[column].clone());
        let all = (0..self.roles.len()).map(Some).chain([None]);
        self.choice("X", all, options.x, label, cx, |options, x| {
            options.x = x;
            if options.split == x {
                options.split = None;
            }
            // The ranges of numbers say nothing about times.
            options.group = Group::Exact;
        })
    }

    fn group_button(&self, role: Role, options: &Options, cx: &Context<Self>) -> AnyElement {
        let label = |group| match group {
            Group::Exact => tr!("Each value"),
            Group::Ranges => tr!("Ranges (histogram)"),
            Group::Hour => tr!("By hour"),
            Group::Day => tr!("By day"),
            Group::Week => tr!("By week"),
            Group::Month => tr!("By month"),
            Group::Year => tr!("By year"),
        };
        let all = Group::all_for(role).iter().copied();
        self.choice(
            tr!("Group X"),
            all,
            options.group,
            move |group| label(group).into(),
            cx,
            |options, group| {
                options.group = group;
            },
        )
    }

    fn combine_button(&self, options: &Options, cx: &Context<Self>) -> AnyElement {
        let label = |combine: Combine| language::message(combine.label()).into_owned().into();
        self.choice(tr!("Combine Y"), Combine::ALL, options.combine, label, cx, |options, combine| {
            options.combine = combine;
        })
    }

    fn split_button(&self, options: &Options, cx: &Context<Self>) -> AnyElement {
        let names = self.names();
        let label = move |column: Option<usize>| column.map_or(tr!("Nothing").into(), |column| names[column].clone());
        let others = (0..self.roles.len()).map(Some).filter(|column| *column != options.x);
        let all = [None].into_iter().chain(others);
        self.choice(tr!("Split by"), all, options.split, label, cx, |options, split| options.split = split)
    }

    fn choice<T: Copy + PartialEq + 'static>(
        &self,
        name: &'static str,
        all: impl IntoIterator<Item = T>,
        current: T,
        label: impl Fn(T) -> SharedString + 'static,
        cx: &Context<Self>,
        choose: impl Fn(&mut Options, T) + 'static,
    ) -> AnyElement {
        let view = cx.weak_entity();
        let button = Button::new(name).accessibility_label(name).with_size(Size::Small);
        choice_from(button, all, current, label, move |chosen, _, cx| {
            let _ = view.update(cx, |view, cx| view.change(cx, |options| choose(options, chosen)));
        })
        .into_any_element()
    }

    /// Several columns can give values.
    fn y_button(&self, options: &Options, cx: &Context<Self>) -> impl IntoElement + use<> {
        let names = self.names();
        let numbers: Vec<(usize, SharedString)> =
            names.iter().cloned().enumerate().filter(|(column, _)| self.roles[*column] == Role::Number).collect();
        let chosen = options.y.clone();
        let label = match chosen[..] {
            [] => tr!("Number of rows").into(),
            [column] => names[column].clone(),
            _ => counted(chosen.len(), "column").into(),
        };
        let view = cx.weak_entity();
        let button = Button::new("Y").accessibility_label("Y").label(label).dropdown_caret(true);
        opens_menu(button.with_size(Size::Small), move |menu, _, cx| {
            let item = |label: SharedString, is_chosen: bool, choose: Rc<dyn Fn(&mut Options)>| {
                let view = view.clone();
                PopupMenuItem::new(label).checked(is_chosen).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |view, cx| view.change(cx, |options| choose(options)));
                })
            };
            let menu = long_menu(menu, numbers.len(), cx);
            let rows = item(tr!("Number of rows").into(), chosen.is_empty(), Rc::new(|options| options.y.clear()));
            numbers.iter().fold(menu.item(rows).separator(), |menu, (column, name)| {
                let (column, is_chosen) = (*column, chosen.contains(column));
                let toggle = Rc::new(move |options: &mut Options| match is_chosen {
                    true => options.y.retain(|other| *other != column),
                    false => options.y.push(column),
                });
                menu.item(item(name.clone(), is_chosen, toggle).disabled(!is_chosen && chosen.len() >= MAX_SERIES))
            })
        })
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn content(&self, options: &Options, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let chart = match &self.chart {
            Ok(chart) => chart,
            Err(reason) => {
                let reason = small_text(reason.clone(), colors.text_muted);
                return h_flex().flex_1().w_full().justify_center().child(reason).into_any_element();
            }
        };
        let (style, legend) = (Style::of(options), legend(options.kind, &chart.panels[0], cx));
        match style.is_list(chart) {
            true => names::list(chart, legend, &self.scroll, cx).into_any_element(),
            false => {
                // Several charts share the legend.
                let (above, mut inside) = if chart.panels.len() > 1 { (legend, None) } else { (None, legend) };
                let plots = (0..chart.panels.len()).map(|panel| {
                    let title = SharedString::from(&chart.panels[panel].title);
                    let plot = ChartPlot::new(chart.clone(), panel, style, cx);
                    let name = tr!("Chart: {title}", title);
                    let plot = div()
                        .id(("plot", panel))
                        .role(gpui_kit::Role::Image)
                        .aria_label(name)
                        .test_support()
                        .flex_1()
                        .min_h_0()
                        .child(plot);
                    let title = small_text(title, colors.text).flex_none().truncate();
                    v_flex()
                        .flex_1()
                        .min_h(MIN_PLOT_HEIGHT)
                        .child(title)
                        .when(panel == 0, |pane| pane.children(inside.take()))
                        .child(plot)
                });
                let plots = v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px(dp(12.))
                    .py(dp(8.))
                    .gap(dp(8.))
                    .children(above)
                    .children(plots);
                plots.id("plots").overflow_y_scroll().into_any_element()
            }
        }
    }
}

impl Render for ChartView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(options) = self.shown.as_ref().map(|shown| shown.options.clone()) else { return div() };
        v_flex().size_full().child(self.controls(&options, cx)).child(self.content(&options, cx))
    }
}

/// Says which rows are here, if the others are not.
pub fn loaded_rows(data: &TableData) -> Option<String> {
    let (before, count) = (data.result.offset as u64, data.result.rows.len() as u64);
    let (first, last) = (grouped(before + 1), grouped(before + count));
    (before > 0 || data.result.has_more).then(|| tr!("Only rows {first}–{last}", first, last))
}

/// Such as "Sum of total by day of created_at and status".
fn title(title: &Title) -> String {
    let Title { what, combine, x, group, split } = title;
    let what = match combine {
        Some(combine) => tr!("{combine} of {names}", combine = language::message(combine.label()), names = what),
        None => what.clone(),
    };
    let title = match (x, group) {
        (None, _) => tr!("{what} by row", what),
        (Some(name), Group::Exact | Group::Ranges) => tr!("{what} by {name}", what, name),
        (Some(name), Group::Hour) => tr!("{what} by hour of {name}", what, name),
        (Some(name), Group::Day) => tr!("{what} by day of {name}", what, name),
        (Some(name), Group::Week) => tr!("{what} by week of {name}", what, name),
        (Some(name), Group::Month) => tr!("{what} by month of {name}", what, name),
        (Some(name), Group::Year) => tr!("{what} by year of {name}", what, name),
    };
    match split {
        Some(name) => tr!("{title} and {name}", title, name),
        None => title,
    }
}

fn columns_of(data: &TableData) -> Vec<(String, ValueKind)> {
    data.columns().iter().map(|column| (column.name.clone(), column.kind)).collect()
}

fn shorten(name: &str) -> SharedString {
    match name.char_indices().nth(BUTTON_LENGTH) {
        Some((end, _)) => format!("{}…", &name[..end]).into(),
        None => name.to_owned().into(),
    }
}

fn color_of(series: &Series, colors: &Palette) -> Hsla {
    series.color.map_or(colors.text_faint, |color| colors.series[color % colors.series.len()])
}

/// Tells which colour belongs to which series. A single one is named by the title.
fn legend(kind: Kind, panel: &Panel, cx: &App) -> Option<Div> {
    let keys = panel.series.iter().map(|series| {
        let key = div().flex_none().bg(color_of(series, &palette(cx)));
        let key = match kind {
            Kind::Bars => key.size(dp(9.)).rounded(dp(2.)),
            Kind::Line => key.w(dp(14.)).h(dp(2.)),
            Kind::Points => key.size(dp(8.)).rounded_full(),
        };
        h_flex().gap(dp(6.)).child(key).child(small_text(series.name.clone(), palette(cx).text_muted))
    });
    let legend = h_flex().flex_none().flex_wrap().gap_x(dp(16.)).gap_y(dp(2.)).py(dp(2.));
    (panel.series.len() > 1).then(|| legend.children(keys))
}
