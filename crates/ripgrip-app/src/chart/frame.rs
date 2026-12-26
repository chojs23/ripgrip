//! Where everything of a chart is.
//!
//! The screen and a saved picture share this, so that they agree. All positions are relative to
//! the top left corner.

use ripgrip_db::chart::{Axis, Chart, Group, Kind, Options, Panel, Role, Series};

pub const LABEL_SIZE: f32 = 11.;
pub const LABEL_HEIGHT: f32 = 15.;
/// Between a label and what it is for.
pub const LABEL_GAP: f32 = 8.;
/// The room above the highest value and next to the last one.
const MARGIN: f32 = 10.;
/// How far apart the marks on the axes are.
const VALUE_DISTANCE: f32 = 32.;
const PLACE_DISTANCE: f32 = 90.;
const MAX_VALUE_MARKS: f32 = 6.;
const MAX_BAR: f32 = 24.;
const BAR_CORNER: f32 = 4.;
pub const DOT: f32 = 8.;
/// So many points cover each other. Smaller ones that let others shine through show where
/// most of them are.
pub const MANY_POINTS: usize = 500;
pub const SMALL_DOT: f32 = 5.;
pub const SMALL_DOT_OPACITY: f32 = 0.55;
/// Names after the ends of so many lines are easy to follow.
const MAX_END_LABELS: usize = 4;
pub const MAX_END_WIDTH: f32 = 140.;

#[derive(Clone, Copy)]
pub struct Style {
    pub kind: Kind,
    /// The bars touch each other, as there is nothing between their ranges.
    pub is_histogram: bool,
}

impl Style {
    pub fn of(options: &Options) -> Self {
        Self { kind: options.kind, is_histogram: options.group == Group::Ranges }
    }

    /// The names of bars can be long, and there can be many. A list has room for both.
    pub fn is_list(self, chart: &Chart) -> bool {
        self.kind == Kind::Bars && chart.role == Role::Name
    }

    /// The width of a bar, and the distance to the next one of the same place.
    fn bar_size(self, count: usize, band: f32) -> (f32, f32) {
        let count = count as f32;
        let gap = if band / count >= 6. { 2. } else { band / count * 0.2 };
        if self.is_histogram && count == 1. {
            return ((band - gap).max(0.5), 0.);
        }
        let room = if band >= 6. { band * 0.8 } else { band };
        let bar = (room / count - gap).clamp(0.5, MAX_BAR);
        (bar, bar + gap)
    }
}

pub struct Frame {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub values: Axis,
    /// The middle of each place.
    pub places: Vec<f32>,
    /// The width of a place, if all have the same.
    pub band: Option<f32>,
    pub place_labels: Vec<(f32, String)>,
    pub end_labels: Vec<(f32, String)>,
    /// The width of a bar, and the distance to the next one of the same place.
    bar: (f32, f32),
}

pub struct Bar {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// How round the end is. The other side stands on the zero line.
    pub corner: f32,
    pub is_negative: bool,
}

impl Frame {
    /// `width_of` measures a text of [`LABEL_SIZE`].
    pub fn new(
        chart: &Chart,
        panel: &Panel,
        style: Style,
        (width, height): (f32, f32),
        width_of: &mut dyn FnMut(&str) -> f32,
    ) -> Self {
        let (top, bottom) = (MARGIN, (height - LABEL_HEIGHT - LABEL_GAP).max(MARGIN + 1.));
        let (low, high) = panel.range();
        let most = ((bottom - top) / VALUE_DISTANCE).clamp(2., MAX_VALUE_MARKS) as usize;
        let values = Axis::of_values(low, high, style.kind == Kind::Bars, most);
        let value_width = values.ticks.iter().map(|(_, label)| width_of(label)).fold(0., f32::max);
        let left = value_width + LABEL_GAP;

        let mut frame = Self {
            left,
            top,
            right: width - MARGIN,
            bottom,
            values,
            places: Vec::new(),
            band: None,
            place_labels: Vec::new(),
            end_labels: Vec::new(),
            bar: (0., 0.),
        };
        frame.end_labels = frame.names_at_ends(panel, style);
        let end_width = frame.end_labels.iter().map(|(_, name)| width_of(name)).fold(0., f32::max);
        if end_width > 0. {
            frame.right -= end_width.min(MAX_END_WIDTH) + LABEL_GAP;
        }
        frame.right = frame.right.max(left + 1.);

        let places = &chart.places;
        if style.kind == Kind::Bars || chart.role == Role::Name {
            let band = (frame.right - left) / places.len() as f32;
            frame.places = (0..places.len()).map(|index| left + band * (index as f32 + 0.5)).collect();
            frame.band = Some(band);
            frame.bar = style.bar_size(panel.series.len(), band);
            // Labels that would touch the next one are left out.
            let widest = places.iter().map(|place| width_of(&place.label)).fold(0., f32::max);
            let step = ((widest + LABEL_GAP * 2.) / band).ceil().max(1.) as usize;
            let labels = frame.places.iter().zip(places).step_by(step);
            frame.place_labels = labels.map(|(at, place)| (*at, place.label.clone())).collect();
        } else {
            // Points at the ends need some room, or they would be on the axis.
            let (start, end) = (left + DOT, (frame.right - DOT).max(left + DOT + 1.));
            let ends = places.first().zip(places.last()).map_or((0., 0.), |(first, last)| (first.at, last.at));
            let most = ((end - start) / PLACE_DISTANCE).max(2.) as usize;
            let axis = Axis::of_places(chart.role, ends.0, ends.1, most);
            let position = |at: f64| start + axis.share(at) as f32 * (end - start);
            frame.places = places.iter().map(|place| position(place.at)).collect();
            frame.place_labels = axis.ticks.iter().map(|(at, label)| (position(*at), label.clone())).collect();
        }
        frame
    }

    /// The names of the lines at their ends. Without them if they would cover each other, as
    /// there is a legend too.
    fn names_at_ends(&self, panel: &Panel, style: Style) -> Vec<(f32, String)> {
        if style.kind != Kind::Line || !(2..=MAX_END_LABELS).contains(&panel.series.len()) {
            return Vec::new();
        }
        let end = |series: &Series| {
            let value = series.values.last().copied().flatten()?;
            Some((self.height_of(value), series.name.clone()))
        };
        let Some(mut labels) = panel.series.iter().map(end).collect::<Option<Vec<_>>>() else { return Vec::new() };
        labels.sort_by(|(a, _), (b, _)| a.total_cmp(b));
        if labels.windows(2).any(|pair| pair[1].0 - pair[0].0 < LABEL_HEIGHT) {
            return Vec::new();
        }
        labels
    }

    pub fn height_of(&self, value: f64) -> f32 {
        self.bottom - self.values.share(value) as f32 * (self.bottom - self.top)
    }

    /// The points of a series, with their place.
    pub fn points<'a>(&'a self, series: &'a Series) -> impl Iterator<Item = (usize, (f32, f32))> + 'a {
        let values = series.values.iter().enumerate();
        values.filter_map(|(place, value)| Some((place, (self.places[place], self.height_of((*value)?)))))
    }

    /// The bars of the series at this index of `count`.
    pub fn bars<'a>(&'a self, series: &'a Series, index: usize, count: usize) -> impl Iterator<Item = Bar> + 'a {
        let (width, distance) = self.bar;
        let all = distance * (count as f32 - 1.) + width;
        let zero = self.height_of(0.);
        self.points(series).map(move |(place, (_, end))| {
            let x = self.places[place] - all / 2. + distance * index as f32;
            let (y, height) = (zero.min(end), (end - zero).abs());
            Bar { x, y, width, height, corner: (width / 2.).min(height).min(BAR_CORNER), is_negative: y >= zero }
        })
    }

    /// Whether the points of a line get dots. A single value has no line, but many dots would
    /// cover it.
    pub fn has_dots(&self, count: usize) -> bool {
        count as f32 * DOT * 3. <= self.right - self.left
    }
}

pub fn is_crowded(chart: &Chart) -> bool {
    chart.places.len() > MANY_POINTS
}
