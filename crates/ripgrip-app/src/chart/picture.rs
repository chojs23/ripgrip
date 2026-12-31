//! Writes a chart as a picture.
//!
//! The chart is drawn once more instead of copied from the screen. So it is sharp, has the same
//! size for every window, and has the names that the screen would have to scroll to.

use std::{
    fmt::Write as _,
    sync::{Arc, LazyLock},
};

use crate::language::tr;
use gpui_kit::{Hsla, Rgba};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{Options, Tree, fontdb::Database},
};
use ripgrip_db::{
    chart::{Chart, Kind, Panel, Series, number_label},
    svg::escape,
};

use super::{
    NOTE_GAP, color_of,
    frame::{
        DOT, Frame, LABEL_GAP, LABEL_HEIGHT, LABEL_SIZE, MAX_END_WIDTH, SMALL_DOT, SMALL_DOT_OPACITY, Style, is_crowded,
    },
    names::{BAR_GAP, BAR_HEIGHT, line_height},
};
use crate::theme::{Palette, TEXT_FONT, TEXT_FONT_FILES, paper};

const WIDTH: f32 = 960.;
const EDGE: f32 = 24.;
const INNER: f32 = WIDTH - 2. * EDGE;
const PLOT_HEIGHT: f32 = 440.;
/// The height of a plot that is one of several.
const PART_HEIGHT: f32 = 240.;
const PART_GAP: f32 = 16.;
const TITLE_SIZE: f32 = 15.;
const TITLE_HEIGHT: f32 = 26.;
const TEXT_SIZE: f32 = 12.;
const TEXT_HEIGHT: f32 = 20.;
const KEY_GAP: f32 = 6.;
const MAX_NAME: f32 = 240.;
const COLUMN_GAP: f32 = 12.;
/// Many programs cannot open pictures of more than 16,384 pixels, which is twice as many
/// because of [`SCALE`].
const MAX_LIST: f32 = 7_800.;
/// Pixels for each point, so that the picture is sharp on a good screen and on paper.
const SCALE: f32 = 2.;

#[derive(Clone, Copy, PartialEq)]
pub enum Weight {
    Regular,
    Bold,
}

/// Measures a text of some size.
pub type Measure<'a> = dyn FnMut(&str, f32, Weight) -> f32 + 'a;

/// `note` tells what the chart leaves out. The reader of a picture cannot find out otherwise.
pub fn to_svg(chart: &Chart, style: Style, note: &str, measure: &mut Measure) -> String {
    let mut page = Page { out: String::new(), y: EDGE, measure, colors: paper() };
    if style.is_list(chart) {
        page.list(chart, note);
    } else {
        page.plots(chart, style, note);
    }
    let (height, body, back) = (page.y + EDGE, page.out, hex(paper().surface));
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{WIDTH}\" height=\"{height:.0}\" \
         viewBox=\"0 0 {WIDTH} {height:.0}\" font-family=\"{TEXT_FONT}, 'Helvetica Neue', 'Segoe UI', Arial, sans-serif\">\n\
         <rect width=\"100%\" height=\"100%\" fill=\"{back}\"/>\n{body}</svg>\n"
    )
}

/// Takes some time, above all for the first picture, which has to look for the fonts of the
/// computer.
pub fn to_png(svg: &str) -> Result<Vec<u8>, String> {
    static FONTS: LazyLock<Arc<Database>> = LazyLock::new(|| {
        let mut fonts = Database::new();
        for file in TEXT_FONT_FILES {
            fonts.load_font_data(file.to_vec());
        }
        // For letters that our font does not have, such as those of Korean.
        fonts.load_system_fonts();
        Arc::new(fonts)
    });
    let options = Options { fontdb: FONTS.clone(), font_family: TEXT_FONT.into(), ..Options::default() };
    let tree = Tree::from_str(svg, &options).map_err(|error| error.to_string())?;
    let pixels = |length: f32| (length * SCALE).round() as u32;
    let mut picture = Pixmap::new(pixels(tree.size().width()), pixels(tree.size().height()))
        .ok_or(tr!("The picture is too large"))?;
    resvg::render(&tree, Transform::from_scale(SCALE, SCALE), &mut picture.as_mut());
    picture.encode_png().map_err(|error| error.to_string())
}

#[derive(Clone, Copy)]
enum Align {
    Left,
    Middle,
    Right,
}

struct Page<'a, 'b> {
    out: String,
    /// Where the next part starts.
    y: f32,
    measure: &'a mut Measure<'b>,
    colors: &'static Palette,
}

impl Page<'_, '_> {
    // ------------------------------------------------------------------------
    // Parts of all charts
    // ------------------------------------------------------------------------

    /// Writes a text whose middle is at this height.
    fn text(&mut self, text: &str, (x, y): (f32, f32), size: f32, color: Hsla, align: Align) {
        self.weighted_text(text, (x, y), size, color, align, Weight::Regular);
    }

    fn weighted_text(&mut self, text: &str, (x, y): (f32, f32), size: f32, color: Hsla, align: Align, weight: Weight) {
        let (anchor, bold) = (
            match align {
                Align::Left => "",
                Align::Middle => " text-anchor=\"middle\"",
                Align::Right => " text-anchor=\"end\"",
            },
            if weight == Weight::Bold { " font-weight=\"600\"" } else { "" },
        );
        // The program that draws the picture can have other fonts, with wider letters.
        let width = (self.measure)(text, size, weight);
        // Not every program knows how to centre a text, so this is where its letters stand.
        let (y, color, text) = (y + size * 0.36, hex(color), escape(text));
        self.write(format_args!(
            "<text x=\"{x:.1}\" y=\"{y:.1}\" font-size=\"{size}\" fill=\"{color}\"{anchor}{bold} \
             textLength=\"{width:.1}\" lengthAdjust=\"spacingAndGlyphs\">{text}</text>\n"
        ));
    }

    fn write(&mut self, text: std::fmt::Arguments) {
        self.out.write_fmt(text).expect("a string takes any text");
    }

    /// Cuts a text that is too long.
    fn fit(&mut self, text: &str, width: f32, size: f32, weight: Weight) -> String {
        if (self.measure)(text, size, weight) <= width {
            return text.to_owned();
        }
        let ends: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
        let cut = |count: usize| format!("{}…", text[..ends[count]].trim_end());
        let count = ends.partition_point(|end| {
            let start = format!("{}…", text[..*end].trim_end());
            (self.measure)(&start, size, weight) <= width
        });
        cut(count.saturating_sub(1))
    }

    fn title(&mut self, title: &str) {
        let title = self.fit(title, INNER, TITLE_SIZE, Weight::Bold);
        let at = (EDGE, self.y + TITLE_HEIGHT / 2. - 3.);
        self.weighted_text(&title, at, TITLE_SIZE, self.colors.text, Align::Left, Weight::Bold);
        self.y += TITLE_HEIGHT;
    }

    /// Tells which colour belongs to which series. A single one is named by the title.
    fn legend(&mut self, kind: Kind, panel: &Panel) {
        if panel.series.len() < 2 {
            return;
        }
        let key_width = if kind == Kind::Line { 14. } else { 9. };
        let mut x = EDGE;
        for series in &panel.series {
            let name = self.fit(&series.name, INNER - key_width - KEY_GAP, TEXT_SIZE, Weight::Regular);
            let width = key_width + KEY_GAP + (self.measure)(&name, TEXT_SIZE, Weight::Regular);
            if x > EDGE && x + width > WIDTH - EDGE {
                (x, self.y) = (EDGE, self.y + TEXT_HEIGHT);
            }
            let (middle, color) = (self.y + TEXT_HEIGHT / 2., hex(color_of(series, self.colors)));
            match kind {
                Kind::Bars => self.write(format_args!(
                    "<rect x=\"{x:.1}\" y=\"{:.1}\" width=\"9\" height=\"9\" rx=\"2\" fill=\"{color}\"/>",
                    middle - 4.5
                )),
                Kind::Line => self.write(format_args!(
                    "<rect x=\"{x:.1}\" y=\"{:.1}\" width=\"14\" height=\"2\" fill=\"{color}\"/>",
                    middle - 1.
                )),
                Kind::Points => self
                    .write(format_args!("<circle cx=\"{:.1}\" cy=\"{middle:.1}\" r=\"4\" fill=\"{color}\"/>", x + 4.5)),
            }
            let at = (x + key_width + KEY_GAP, middle);
            self.text(&name, at, TEXT_SIZE, self.colors.text_muted, Align::Left);
            x += width + 16.;
        }
        self.y += TEXT_HEIGHT + 4.;
    }

    fn note(&mut self, note: &str) {
        if !note.is_empty() {
            let at = (EDGE, self.y + 6. + TEXT_HEIGHT / 2.);
            self.text(note, at, TEXT_SIZE, self.colors.text_muted, Align::Left);
            self.y += 6. + TEXT_HEIGHT;
        }
    }

    // ------------------------------------------------------------------------
    // Charts with axes
    // ------------------------------------------------------------------------

    fn plots(&mut self, chart: &Chart, style: Style, note: &str) {
        let is_one = chart.panels.len() == 1;
        if !is_one {
            // Several charts share the legend.
            self.legend(style.kind, &chart.panels[0]);
        }
        for (index, panel) in chart.panels.iter().enumerate() {
            if index > 0 {
                self.y += PART_GAP;
            }
            self.title(&panel.title);
            if is_one {
                self.legend(style.kind, panel);
            }
            let height = if is_one { PLOT_HEIGHT } else { PART_HEIGHT };
            let mut width_of = |text: &str| (self.measure)(text, LABEL_SIZE, Weight::Regular);
            let frame = Frame::new(chart, panel, style, (INNER, height), &mut width_of);
            let top = self.y;
            self.write(format_args!("<g transform=\"translate({EDGE} {top:.1})\">\n"));
            self.axes(&frame);
            match style.kind {
                Kind::Bars => self.bars(&frame, panel),
                Kind::Line => self.lines(&frame, panel),
                Kind::Points => self.points(&frame, panel, is_crowded(chart)),
            }
            self.write(format_args!("</g>\n"));
            self.y += height;
        }
        self.note(note);
    }

    fn axes(&mut self, frame: &Frame) {
        let colors = self.colors;
        for (value, label) in &frame.values.ticks {
            let y = frame.height_of(*value);
            let color = hex(if *value == 0. { colors.control_edge } else { colors.border });
            self.write(format_args!(
                "<rect x=\"{:.1}\" y=\"{:.0}\" width=\"{:.1}\" height=\"1\" fill=\"{color}\"/>",
                frame.left,
                y.round(),
                frame.right - frame.left
            ));
            self.text(label, (frame.left - LABEL_GAP, y), LABEL_SIZE, colors.text_muted, Align::Right);
        }
        let below = frame.bottom + (LABEL_GAP + LABEL_HEIGHT) / 2.;
        for (x, label) in &frame.place_labels {
            self.text(label, (*x, below), LABEL_SIZE, colors.text_muted, Align::Middle);
        }
        for (y, label) in &frame.end_labels {
            let label = self.fit(label, MAX_END_WIDTH, LABEL_SIZE, Weight::Regular);
            self.text(&label, (frame.right + LABEL_GAP, *y), LABEL_SIZE, colors.text_muted, Align::Left);
        }
    }

    fn bars(&mut self, frame: &Frame, panel: &Panel) {
        for (index, series) in panel.series.iter().enumerate() {
            self.colored(series, "");
            for bar in frame.bars(series, index, panel.series.len()) {
                let (round, flat) = (bar.corner, 0.);
                let corners = if bar.is_negative { [flat, flat, round, round] } else { [round, round, flat, flat] };
                self.bar((bar.x, bar.y), (bar.width, bar.height), corners);
            }
            self.write(format_args!("</g>\n"));
        }
    }

    fn lines(&mut self, frame: &Frame, panel: &Panel) {
        for series in &panel.series {
            let points: Vec<(f32, f32)> = frame.points(series).map(|(_, point)| point).collect();
            let color = hex(color_of(series, self.colors));
            self.write(format_args!(
                "<polyline fill=\"none\" stroke=\"{color}\" stroke-width=\"2\" stroke-linejoin=\"round\" points=\""
            ));
            for (x, y) in &points {
                self.write(format_args!("{x:.1},{y:.1} "));
            }
            self.write(format_args!("\"/>\n"));
            if frame.has_dots(points.len()) {
                self.dots(series, points.into_iter());
            }
        }
    }

    fn points(&mut self, frame: &Frame, panel: &Panel, is_crowded: bool) {
        for series in &panel.series {
            let points = frame.points(series).map(|(_, point)| point);
            if !is_crowded {
                self.dots(series, points);
                continue;
            }
            self.colored(series, &format!(" fill-opacity=\"{SMALL_DOT_OPACITY}\""));
            for (x, y) in points {
                self.write(format_args!("<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"{}\"/>", SMALL_DOT / 2.));
            }
            self.write(format_args!("</g>\n"));
        }
    }

    /// A ring in the colour of the background keeps a dot apart from what is behind it.
    fn dots(&mut self, series: &Series, points: impl Iterator<Item = (f32, f32)>) {
        let ring = hex(self.colors.surface);
        self.colored(series, &format!(" stroke=\"{ring}\" stroke-width=\"2\""));
        for (x, y) in points {
            // Half of the ring covers the dot.
            self.write(format_args!("<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"{}\"/>", DOT / 2. + 1.));
        }
        self.write(format_args!("</g>\n"));
    }

    /// Starts a group of shapes that belong to a series.
    fn colored(&mut self, series: &Series, more: &str) {
        let color = hex(color_of(series, self.colors));
        self.write(format_args!("<g fill=\"{color}\"{more}>"));
    }

    /// The corners start at the top left one and go around clockwise.
    fn bar(&mut self, (x, y): (f32, f32), (width, height): (f32, f32), corners: [f32; 4]) {
        let [a, b, c, d] = corners;
        let arc = |radius: f32, x: f32, y: f32| match radius > 0. {
            true => format!("a{radius:.2} {radius:.2} 0 0 1 {:.2} {:.2}", x * radius, y * radius),
            false => String::new(),
        };
        self.write(format_args!(
            "<path d=\"M{:.2} {y:.2}h{:.2}{}v{:.2}{}h{:.2}{}v{:.2}{}z\"/>",
            x + a,
            width - a - b,
            arc(b, 1., 1.),
            height - b - c,
            arc(c, -1., 1.),
            c + d - width,
            arc(d, -1., -1.),
            a + d - height,
            arc(a, 1., -1.),
        ));
    }

    // ------------------------------------------------------------------------
    // A line for each name
    // ------------------------------------------------------------------------

    fn list(&mut self, chart: &Chart, note: &str) {
        let line = line_height(chart);
        let shown = chart.places.len().min((MAX_LIST / line) as usize);
        let names: Vec<String> = chart.places[..shown]
            .iter()
            .map(|place| self.fit(&place.label, MAX_NAME, TEXT_SIZE, Weight::Regular))
            .collect();
        let widths = names.iter().map(|name| (self.measure)(name, TEXT_SIZE, Weight::Regular));
        let left = EDGE + widths.fold(0., f32::max) + COLUMN_GAP;
        let count = chart.panels.len() as f32;
        let width = (WIDTH - EDGE - left - COLUMN_GAP * (count - 1.)) / count;
        let column = |index: usize| left + (width + COLUMN_GAP) * index as f32;

        if let [panel] = &chart.panels[..] {
            self.title(&panel.title);
        }
        self.legend(Kind::Bars, &chart.panels[0]);
        if chart.panels.len() > 1 {
            for (index, panel) in chart.panels.iter().enumerate() {
                let title = self.fit(&panel.title, width, TEXT_SIZE, Weight::Bold);
                let at = (column(index), self.y + TEXT_HEIGHT / 2.);
                self.weighted_text(&title, at, TEXT_SIZE, self.colors.text, Align::Left, Weight::Bold);
            }
            self.y += TEXT_HEIGHT;
        }
        self.y += 4.;
        for (index, name) in names.iter().enumerate() {
            let at = (left - COLUMN_GAP, self.y + line * (index as f32 + 0.5));
            self.text(name, at, TEXT_SIZE, self.colors.text_muted, Align::Right);
        }
        for (index, panel) in chart.panels.iter().enumerate() {
            self.column(panel, shown, line, column(index), width);
        }
        self.y += line * shown as f32;

        let hidden = chart.places.len() - shown;
        let hidden = (hidden > 0).then(|| tr!("{count} more are not shown", count = number_label(hidden as f64)));
        let notes: Vec<&str> = hidden.as_deref().into_iter().chain([note]).filter(|note| !note.is_empty()).collect();
        self.note(&notes.join(NOTE_GAP));
    }

    /// The bars of a panel. They start at zero, which is not at the left if there are negative
    /// values.
    fn column(&mut self, panel: &Panel, shown: usize, line: f32, left: f32, width: f32) {
        let values: Vec<f64> =
            panel.series.iter().flat_map(|series| series.values[..shown].iter().flatten().copied()).collect();
        let (low, high) = values.iter().fold((0_f64, 0_f64), |(low, high), value| (low.min(*value), high.max(*value)));
        let labels = values.iter().map(|value| (self.measure)(&number_label(*value), TEXT_SIZE, Weight::Regular));
        // Next to the longest bar, there is room for its value.
        let room = labels.fold(0., f32::max) + KEY_GAP;
        let before = if low < 0. { room } else { 0. };
        let scale = if high > low { f64::from((width - room - before).max(1.)) / (high - low) } else { 0. };
        let zero = left + before + (-low * scale) as f32;

        let (top, height, edge) = (self.y, line * shown as f32, hex(self.colors.control_edge));
        self.write(format_args!(
            "<rect x=\"{:.1}\" y=\"{top:.1}\" width=\"1\" height=\"{height:.1}\" fill=\"{edge}\"/>\n",
            zero - 1.
        ));
        let bars = panel.series.len() as f32;
        let above = (line - BAR_HEIGHT * bars - BAR_GAP * (bars - 1.)) / 2.;
        for (index, series) in panel.series.iter().enumerate() {
            let top = self.y + above + (BAR_HEIGHT + BAR_GAP) * index as f32;
            let values = series.values[..shown].iter().enumerate();
            let values: Vec<(f32, f64)> =
                values.filter_map(|(place, value)| Some((top + line * place as f32, (*value)?))).collect();
            let length = |value: f64| ((value.abs() * scale) as f32).max(1.);
            self.colored(series, "");
            for (y, value) in &values {
                let length = length(*value);
                let round = length.min(4.);
                match *value < 0. {
                    true => self.bar((zero - length, *y), (length, BAR_HEIGHT), [round, 0., 0., round]),
                    false => self.bar((zero, *y), (length, BAR_HEIGHT), [0., round, round, 0.]),
                }
            }
            self.write(format_args!("</g>\n"));
            for (y, value) in &values {
                let (end, align) = match *value < 0. {
                    true => (zero - length(*value) - KEY_GAP, Align::Right),
                    false => (zero + length(*value) + KEY_GAP, Align::Left),
                };
                let at = (end, y + BAR_HEIGHT / 2.);
                self.text(&number_label(*value), at, TEXT_SIZE, self.colors.text, align);
            }
        }
    }
}

fn hex(color: Hsla) -> String {
    let Rgba { r, g, b, .. } = color.to_rgb();
    let [r, g, b] = [r, g, b].map(|part| (part * 255.).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[cfg(test)]
mod tests {
    use ripgrip_db::chart::{Place, Role};

    use super::*;

    fn chart(role: Role, count: usize) -> Chart {
        let places = (0..count).map(|index| Place { at: index as f64, label: format!("도시 <{index}>") });
        let values = (0..count).map(|index| Some(index as f64 * 1.5)).collect();
        let series = Series { name: "total".into(), color: Some(0), values };
        let panel = Panel { title: "total by city".into(), series: vec![series] };
        Chart { role, places: places.collect(), panels: vec![panel], left_out: 0 }
    }

    fn draw(chart: &Chart, kind: Kind, note: &str) -> String {
        let style = Style { kind, is_histogram: false };
        to_svg(chart, style, note, &mut |text, size, _| text.chars().count() as f32 * size * 0.6)
    }

    #[test]
    fn a_picture_has_the_names_that_the_screen_scrolls_to_and_says_what_is_missing() {
        let svg = draw(&chart(Role::Name, 60), Kind::Bars, "Only rows 1–60");
        for text in ["total by city", "도시 &lt;0&gt;", "도시 &lt;59&gt;", "88.5", "Only rows 1–60"] {
            assert!(svg.contains(&format!(">{text}</text>")), "{text} is missing in {svg}");
        }
        let png = Pixmap::decode_png(&to_png(&svg).unwrap()).unwrap();
        assert_eq!(png.width(), 1920);
        assert!(png.height() > 60 * 26 * 2, "{} pixels are not enough for 60 names", png.height());
        let blue = png.pixels().iter().filter(|pixel| pixel.blue() > 200 && pixel.red() < 100).count();
        assert!(blue > 100_000, "only {blue} pixels belong to bars");
    }

    #[test]
    fn long_names_stay_inside_the_picture_with_any_font() {
        let mut chart = chart(Role::Name, 2);
        chart.places[0].label = "경기도 성남시 분당구 판교역로 235 에이치스퀘어 엔동".into();
        let png = Pixmap::decode_png(&to_png(&draw(&chart, Kind::Bars, "")).unwrap()).unwrap();
        let edge = (EDGE * SCALE) as usize - 4;
        let is_empty = |line: &[_]| line[..edge].iter().all(|pixel| *pixel == line[0]);
        assert!(png.pixels().chunks(png.width() as usize).all(is_empty), "a name goes over the edge");
    }
}
