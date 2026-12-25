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
use rdg_db::chart::{Chart, Kind, Panel, Series, number_label};

use super::{
    color_of,
    frame::{DOT, Frame, LABEL_GAP, LABEL_HEIGHT, LABEL_SIZE, SMALL_DOT, SMALL_DOT_OPACITY, Style, is_crowded},
};
use crate::theme::palette;

/// How far the pointer may be away from a point.
const REACH: f32 = 24.;
const TOOLTIP_LINE: f32 = 22.;
const TOOLTIP_PADDING: f32 = 18.;

pub struct ChartPlot {
    chart: Rc<Chart>,
    panel: usize,
    style: Style,
    colors: Vec<Hsla>,
    /// Where everything is. It depends on the size, which is only known later.
    frame: Option<Frame>,
}

impl ChartPlot {
    pub fn new(chart: Rc<Chart>, panel: usize, style: Style, cx: &App) -> Self {
        let colors = chart.panels[panel].series.iter().map(|series| color_of(series, palette(cx))).collect();
        Self { chart, panel, style, colors, frame: None }
    }

    fn panel(&self) -> &Panel {
        &self.chart.panels[self.panel]
    }

    fn colored_series(&self) -> impl Iterator<Item = (&Series, Hsla)> {
        self.panel().series.iter().zip(self.colors.iter().copied())
    }

    fn paint_axes(&self, frame: &Frame, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let colors = palette(cx);
        let mut labels = Vec::new();
        let label = |text: &str, x: f32, y: f32, align| {
            Text::new(SharedString::from(text), point(px(x), px(y)), colors.text_muted)
                .font_size(px(LABEL_SIZE))
                .align(align)
        };
        for (value, text) in &frame.values.ticks {
            let y = frame.height_of(*value);
            let color = if *value == 0. { colors.control_edge } else { colors.border };
            let line = Bounds::new(
                bounds.origin + point(px(frame.left), px(y.round())),
                size(px(frame.right - frame.left), px(1.)),
            );
            window.paint_quad(fill(line, color));
            labels.push(label(text, frame.left - LABEL_GAP, y - LABEL_HEIGHT / 2., TextAlign::Right));
        }
        for (x, text) in &frame.place_labels {
            labels.push(label(text, *x, frame.bottom + LABEL_GAP / 2., TextAlign::Center));
        }
        for (y, text) in &frame.end_labels {
            labels.push(label(text, frame.right + LABEL_GAP, y - LABEL_HEIGHT / 2., TextAlign::Left));
        }
        PlotLabel::new(labels).paint(&bounds, window, cx);
    }

    fn paint_bars(&self, frame: &Frame, bounds: Bounds<Pixels>, window: &mut Window) {
        for (index, (series, color)) in self.colored_series().enumerate() {
            for bar in frame.bars(series, index, self.colors.len()) {
                let place =
                    Bounds::new(bounds.origin + point(px(bar.x), px(bar.y)), size(px(bar.width), px(bar.height)));
                let (round, flat) = (px(bar.corner), px(0.));
                let corners = match bar.is_negative {
                    true => Corners { top_left: flat, top_right: flat, bottom_left: round, bottom_right: round },
                    false => Corners { top_left: round, top_right: round, bottom_left: flat, bottom_right: flat },
                };
                window.paint_quad(fill(place, color).corner_radii(corners));
            }
        }
    }

    fn paint_lines(&self, frame: &Frame, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        for (index, (series, color)) in self.colored_series().enumerate() {
            let points: Vec<(f32, f32)> = frame.points(series).map(|(_, point)| point).collect();
            let dots = if frame.has_dots(points.len()) { points.clone() } else { Vec::new() };
            let line = Line::new()
                .data(points)
                .x(|(x, _): &(f32, f32)| Some(*x))
                .y(|(_, y): &(f32, f32)| Some(*y))
                .stroke(color)
                .stroke_width(px(2.))
                .curve(Curve::Linear);
            PathCaches::for_paint("lines", window, cx)
                .update(cx, |caches, _| line.paint_cached(&bounds, caches.slot(index), window));
            for dot in dots {
                paint_dot(dot, color, bounds, window, cx);
            }
        }
    }

    fn paint_points(&self, frame: &Frame, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
        let is_crowded = is_crowded(&self.chart);
        for (series, color) in self.colored_series() {
            for (_, at) in frame.points(series) {
                match is_crowded {
                    true => paint_circle(at, SMALL_DOT, color.opacity(SMALL_DOT_OPACITY), bounds, window),
                    false => paint_dot(at, color, bounds, window, cx),
                }
            }
        }
    }
}

fn paint_circle((x, y): (f32, f32), width: f32, color: Hsla, bounds: Bounds<Pixels>, window: &mut Window) {
    let circle = Bounds::centered_at(bounds.origin + point(px(x), px(y)), size(px(width), px(width)));
    window.paint_quad(fill(circle, color).corner_radii(px(width / 2.)));
}

/// A ring in the colour of the background keeps it apart from what is behind it.
fn paint_dot(at: (f32, f32), color: Hsla, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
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
        let size = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        let mut width_of = |text: &str| measure_text_width(&SharedString::from(text), px(LABEL_SIZE), window);
        self.frame = Some(Frame::new(&self.chart, self.panel(), self.style, size, &mut width_of));
        Vec::new()
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let Some(frame) = &self.frame else { return };
        self.paint_axes(frame, bounds, window, cx);
        match self.style.kind {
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
        let nearest = match self.style.kind {
            Kind::Points => {
                let points = self.panel().series.iter().flat_map(|series| frame.points(series));
                let distances = points.map(|(place, at)| (place, (at.0 - x).hypot(at.1 - y)));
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
        let values: Vec<_> = self
            .colored_series()
            .filter_map(|(series, color)| Some((color, series.name.clone(), series.values[state.index]?)))
            .collect();
        let line = CrossLine::new(state.cross_line).span(frame.top, frame.bottom - frame.top);
        let line = match (self.style.kind, frame.band) {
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
        let tooltip = if self.style.kind == Kind::Points { tooltip } else { tooltip.cross_line(line) };
        let tooltip = if self.style.kind == Kind::Bars { tooltip } else { tooltip.dots(dots.collect::<Vec<_>>()) };
        let tooltip = values
            .into_iter()
            .fold(tooltip, |tooltip, (color, name, value)| tooltip.row(color, name, number_label(value)));
        Some(tooltip.into_any_element())
    }
}
