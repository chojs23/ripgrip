//! Draws bars, lines and points along an axis.
//!
//! The library has charts too. But they draw a single series, and put the days of a year next to
//! each other even if some are missing.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Bounds, Corners, ElementId, Hsla, IntoElement, Pixels, Point, SharedString, TextAlign, Window,
    component::plot::{
        Curve, PathCaches, Plot, PlotElement, PlotLabel,
        label::{Text, measure_text_width},
        shape::Line,
        tooltip::{CrossLine, Dot, Tooltip, TooltipState},
    },
    fill, point, px, size,
};
use rdg_db::chart::{Axis, Chart, Kind, Panel, Role, number_label};

use super::color_of;
use crate::theme::palette;

const LABEL_SIZE: Pixels = px(11.);
const LABEL_HEIGHT: f32 = 15.;
/// Between a label and what it is for.
const LABEL_GAP: f32 = 8.;
/// The room above the highest value and next to the last one.
const MARGIN: f32 = 10.;
/// How far apart the marks on the axes are.
const VALUE_DISTANCE: f32 = 32.;
const PLACE_DISTANCE: f32 = 90.;
const MAX_VALUE_MARKS: f32 = 6.;
const MAX_BAR: f32 = 24.;
const DOT: f32 = 8.;
/// So many points cover each other. Smaller ones that let others shine through show where
/// most of them are.
const MANY_POINTS: usize = 500;
const SMALL_DOT: f32 = 5.;
const SMALL_DOT_OPACITY: f32 = 0.55;
/// How far the pointer may be away from a point.
const REACH: f32 = 24.;
/// Names after the ends of so many lines are easy to follow.
const MAX_END_LABELS: usize = 4;
const MAX_END_WIDTH: f32 = 140.;
const TOOLTIP_LINE: f32 = 22.;
const TOOLTIP_PADDING: f32 = 18.;

pub struct ChartPlot {
    chart: Rc<Chart>,
    panel: usize,
    kind: Kind,
    /// The bars touch each other, as there is nothing between their ranges.
    is_histogram: bool,
    colors: Vec<Hsla>,
    /// Where everything is. It depends on the size, which is only known later.
    frame: Option<Frame>,
}

/// All positions are relative to the plot.
struct Frame {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    values: Axis,
    /// The middle of each place.
    places: Vec<f32>,
    /// The width of a place, if all have the same.
    band: Option<f32>,
    place_labels: Vec<(f32, SharedString)>,
    end_labels: Vec<(f32, SharedString)>,
}

impl Frame {
    fn height_of(&self, value: f64) -> f32 {
        self.bottom - self.values.share(value) as f32 * (self.bottom - self.top)
    }
}

impl ChartPlot {
    pub fn new(chart: Rc<Chart>, panel: usize, kind: Kind, is_histogram: bool, cx: &App) -> Self {
        let colors = chart.panels[panel].series.iter().map(|series| color_of(series, cx)).collect();
        Self { chart, panel, kind, is_histogram, colors, frame: None }
    }

    fn panel(&self) -> &Panel {
        &self.chart.panels[self.panel]
    }

    fn measure(&self, bounds: Bounds<Pixels>, window: &mut Window) -> Frame {
        let (width, height) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        let mut width_of = |text: &SharedString| measure_text_width(text, LABEL_SIZE, window);
        let (top, bottom) = (MARGIN, (height - LABEL_HEIGHT - LABEL_GAP).max(MARGIN + 1.));
        let (low, high) = self.panel().range();
        let most = ((bottom - top) / VALUE_DISTANCE).clamp(2., MAX_VALUE_MARKS) as usize;
        let values = Axis::of_values(low, high, self.kind == Kind::Bars, most);
        let value_width = values.ticks.iter().map(|(_, label)| width_of(&label.into())).fold(0., f32::max);
        let left = value_width + LABEL_GAP;

        let mut frame = Frame {
            left,
            top,
            right: width - MARGIN,
            bottom,
            values,
            places: Vec::new(),
            band: None,
            place_labels: Vec::new(),
            end_labels: Vec::new(),
        };
        frame.end_labels = self.end_labels(&frame);
        let end_width = frame.end_labels.iter().map(|(_, name)| width_of(name)).fold(0., f32::max);
        if end_width > 0. {
            frame.right -= end_width.min(MAX_END_WIDTH) + LABEL_GAP;
        }
        frame.right = frame.right.max(left + 1.);

        let places = &self.chart.places;
        if self.kind == Kind::Bars || self.chart.role == Role::Name {
            let band = (frame.right - left) / places.len() as f32;
            frame.places = (0..places.len()).map(|index| left + band * (index as f32 + 0.5)).collect();
            frame.band = Some(band);
            // Labels that would touch the next one are left out.
            let label = |index: usize| SharedString::from(&places[index].label);
            let widest = (0..places.len()).map(|index| width_of(&label(index))).fold(0., f32::max);
            let step = ((widest + LABEL_GAP * 2.) / band).ceil().max(1.) as usize;
            frame.place_labels =
                (0..places.len()).step_by(step).map(|index| (frame.places[index], label(index))).collect();
        } else {
            // Points at the ends need some room, or they would be on the axis.
            let (start, end) = (left + DOT, (frame.right - DOT).max(left + DOT + 1.));
            let ends = places.first().zip(places.last()).map_or((0., 0.), |(first, last)| (first.at, last.at));
            let most = ((end - start) / PLACE_DISTANCE).max(2.) as usize;
            let axis = Axis::of_places(self.chart.role, ends.0, ends.1, most);
            let position = |at: f64| start + axis.share(at) as f32 * (end - start);
            frame.places = places.iter().map(|place| position(place.at)).collect();
            frame.place_labels = axis.ticks.iter().map(|(at, label)| (position(*at), label.into())).collect();
        }
        frame
    }

    /// The names of the lines at their ends. Without them if they would cover each other, as
    /// there is a legend too.
    fn end_labels(&self, frame: &Frame) -> Vec<(f32, SharedString)> {
        let series = &self.panel().series;
        if self.kind != Kind::Line || !(2..=MAX_END_LABELS).contains(&series.len()) {
            return Vec::new();
        }
        let end = |series: &rdg_db::chart::Series| {
            let value = series.values.last().copied().flatten()?;
            Some((frame.height_of(value), SharedString::from(&series.name)))
        };
        let Some(mut labels) = series.iter().map(end).collect::<Option<Vec<_>>>() else { return Vec::new() };
        labels.sort_by(|(a, _), (b, _)| a.total_cmp(b));
        if labels.windows(2).any(|pair| pair[1].0 - pair[0].0 < LABEL_HEIGHT) {
            return Vec::new();
        }
        labels
    }

    /// The width of a bar, and the distance to the next one of the same place.
    fn bar_size(&self, band: f32) -> (f32, f32) {
        let count = self.panel().series.len() as f32;
        let gap = if band / count >= 6. { 2. } else { band / count * 0.2 };
        if self.is_histogram && count == 1. {
            return ((band - gap).max(0.5), 0.);
        }
        let room = if band >= 6. { band * 0.8 } else { band };
        let bar = (room / count - gap).clamp(0.5, MAX_BAR);
        (bar, bar + gap)
    }

    /// The points of a series, with their place.
    fn points<'a>(&'a self, frame: &'a Frame, series: usize) -> impl Iterator<Item = (usize, Point<Pixels>)> + 'a {
        let values = self.panel().series[series].values.iter().enumerate();
        values
            .filter_map(|(place, value)| Some((place, point(px(frame.places[place]), px(frame.height_of((*value)?))))))
    }

    fn paint_axes(&self, frame: &Frame, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let colors = palette(cx);
        let mut labels = Vec::new();
        let label = |text: SharedString, x: f32, y: f32, align| {
            Text::new(text, point(px(x), px(y)), colors.text_muted).font_size(LABEL_SIZE).align(align)
        };
        for (value, text) in &frame.values.ticks {
            let y = frame.height_of(*value);
            let color = if *value == 0. { colors.control_edge } else { colors.border };
            let line = Bounds::new(
                bounds.origin + point(px(frame.left), px(y.round())),
                size(px(frame.right - frame.left), px(1.)),
            );
            window.paint_quad(fill(line, color));
            labels.push(label(text.into(), frame.left - LABEL_GAP, y - LABEL_HEIGHT / 2., TextAlign::Right));
        }
        for (x, text) in &frame.place_labels {
            labels.push(label(text.clone(), *x, frame.bottom + LABEL_GAP / 2., TextAlign::Center));
        }
        for (y, text) in &frame.end_labels {
            labels.push(label(text.clone(), frame.right + LABEL_GAP, y - LABEL_HEIGHT / 2., TextAlign::Left));
        }
        PlotLabel::new(labels).paint(&bounds, window, cx);
    }

    fn paint_bars(&self, frame: &Frame, bounds: Bounds<Pixels>, window: &mut Window) {
        let (width, distance) = self.bar_size(frame.band.unwrap_or(1.));
        let all = distance * (self.colors.len() as f32 - 1.) + width;
        let zero = frame.height_of(0.);
        for (series, color) in self.colors.iter().enumerate() {
            for (place, end) in self.points(frame, series) {
                let x = frame.places[place] - all / 2. + distance * series as f32;
                let (y, end) = (zero.min(end.y.as_f32()), zero.max(end.y.as_f32()));
                let bar = Bounds::new(bounds.origin + point(px(x), px(y)), size(px(width), px(end - y)));
                let round = px((width / 2.).min(end - y).min(4.));
                let flat = px(0.);
                let corners = match y < zero {
                    true => Corners { top_left: round, top_right: round, bottom_left: flat, bottom_right: flat },
                    false => Corners { top_left: flat, top_right: flat, bottom_left: round, bottom_right: round },
                };
                window.paint_quad(fill(bar, *color).corner_radii(corners));
            }
        }
    }

    fn paint_lines(&self, frame: &Frame, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        for (series, color) in self.colors.iter().enumerate() {
            let points: Vec<Point<Pixels>> = self.points(frame, series).map(|(_, point)| point).collect();
            // A single value has no line. Many dots would cover it.
            let is_sparse = points.len() as f32 * DOT * 3. <= frame.right - frame.left;
            let dots = if is_sparse { points.clone() } else { Vec::new() };
            let line = Line::new()
                .data(points)
                .x(|point: &Point<Pixels>| Some(point.x.as_f32()))
                .y(|point: &Point<Pixels>| Some(point.y.as_f32()))
                .stroke(*color)
                .stroke_width(px(2.))
                .curve(Curve::Linear);
            PathCaches::for_paint("lines", window, cx)
                .update(cx, |caches, _| line.paint_cached(&bounds, caches.slot(series), window));
            for dot in dots {
                paint_dot(dot, *color, bounds, window, cx);
            }
        }
    }

    fn paint_points(&self, frame: &Frame, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
        let is_crowded = self.chart.places.len() > MANY_POINTS;
        for (series, color) in self.colors.iter().enumerate() {
            for (_, at) in self.points(frame, series) {
                match is_crowded {
                    true => paint_circle(at, SMALL_DOT, color.opacity(SMALL_DOT_OPACITY), bounds, window),
                    false => paint_dot(at, *color, bounds, window, cx),
                }
            }
        }
    }
}

fn paint_circle(at: Point<Pixels>, width: f32, color: Hsla, bounds: Bounds<Pixels>, window: &mut Window) {
    let circle = Bounds::centered_at(bounds.origin + at, size(px(width), px(width)));
    window.paint_quad(fill(circle, color).corner_radii(px(width / 2.)));
}

/// A ring in the colour of the background keeps it apart from what is behind it.
fn paint_dot(at: Point<Pixels>, color: Hsla, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
    paint_circle(at, DOT + 4., palette(cx).island, bounds, window);
    paint_circle(at, DOT, color, bounds, window);
}

impl IntoElement for ChartPlot {
    type Element = PlotElement<Self>;

    fn into_element(self) -> Self::Element {
        PlotElement::new(self)
    }
}

impl Plot for ChartPlot {
    fn prepaint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, _: &mut App) -> Vec<AnyElement> {
        self.frame = Some(self.measure(bounds, window));
        Vec::new()
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let Some(frame) = &self.frame else { return };
        self.paint_axes(frame, bounds, window, cx);
        match self.kind {
            Kind::Bars => self.paint_bars(frame, bounds, window),
            Kind::Line => self.paint_lines(frame, bounds, window, cx),
            Kind::Points => self.paint_points(frame, bounds, window, cx),
        }
    }

    fn id(&self) -> Option<ElementId> {
        Some(("chart", self.panel).into())
    }

    /// Finds the place under the pointer. For points that is the nearest one, and otherwise only
    /// the distance from the left matters.
    fn tooltip_state(&self, position: Point<Pixels>, _: Bounds<Pixels>, _: &App) -> Option<TooltipState> {
        let frame = self.frame.as_ref()?;
        let (x, y) = (position.x.as_f32(), position.y.as_f32());
        if x < frame.left || x > frame.right || y > frame.bottom {
            return None;
        }
        let nearest = match self.kind {
            Kind::Points => {
                let points = (0..self.colors.len()).flat_map(|series| self.points(frame, series));
                let distances = points.map(|(place, at)| (place, (at.x.as_f32() - x).hypot(at.y.as_f32() - y)));
                distances.filter(|(_, distance)| *distance <= REACH).min_by(|(_, a), (_, b)| a.total_cmp(b))
            }
            _ => {
                let distances = frame.places.iter().map(|place| (place - x).abs()).enumerate();
                distances.min_by(|(_, a), (_, b)| a.total_cmp(b))
            }
        };
        let (place, _) = nearest?;
        let values = self.panel().series.iter().map(|series| series.values[place]);
        let at = px(frame.places[place]);
        let dots = values.flatten().map(|value| point(at, px(frame.height_of(value)))).collect();
        Some(TooltipState::new(place, point(at, position.y), dots))
    }

    fn tooltip(
        &self,
        state: &TooltipState,
        cursor: Point<Pixels>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let frame = self.frame.as_ref()?;
        let place = self.chart.places.get(state.index)?;
        let series = self.panel().series.iter().zip(&self.colors);
        let values: Vec<_> = series
            .filter_map(|(series, color)| Some((*color, series.name.clone(), series.values[state.index]?)))
            .collect();
        let line = CrossLine::new(state.cross_line).span(frame.top, frame.bottom - frame.top);
        let line = match (self.kind, frame.band) {
            (Kind::Bars, Some(band)) => line.band(px(band)),
            _ => line,
        };
        let surface = palette(cx).island;
        let dots = state
            .dots
            .iter()
            .zip(&values)
            .map(|(at, (color, ..))| Dot::new(*at).size(px(DOT)).halo(px(DOT * 2.5)).stroke(surface).fill(*color));
        // The library keeps the box inside of the plot sideways, but a long one can reach below
        // the window.
        let height = px(TOOLTIP_PADDING + TOOLTIP_LINE * (values.len() + 1) as f32);
        let lowest = window.viewport_size().height - bounds.top() - height - px(LABEL_GAP);
        let cursor = point(cursor.x, if cursor.y < bounds.size.height / 2. { cursor.y.min(lowest) } else { cursor.y });
        let tooltip = Tooltip::new(cursor, bounds.size).gap(px(LABEL_GAP)).title(place.label.clone());
        let tooltip = if self.kind == Kind::Points { tooltip } else { tooltip.cross_line(line) };
        let tooltip = if self.kind == Kind::Bars { tooltip } else { tooltip.dots(dots.collect::<Vec<_>>()) };
        let tooltip = values
            .into_iter()
            .fold(tooltip, |tooltip, (color, name, value)| tooltip.row(color, name, number_label(value)));
        Some(tooltip.into_any_element())
    }
}
