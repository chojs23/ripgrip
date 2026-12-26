//! Draws the world, and the shapes of the rows on it.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gpui_kit::{
    App, Bounds, Hsla, Path, PathBuilder, Pixels, SharedString, TextAlign, Window, canvas,
    component::plot::{
        PlotLabel,
        label::{Text, measure_text_width},
    },
    fill, point,
    prelude::*,
    px, size,
};
use ripgrip_db::map::{Ground, Map, Outline, Pixel, Shape, View, World};

use crate::{
    action::grouped,
    chart::{DOT, MANY_POINTS, SMALL_DOT, SMALL_DOT_OPACITY},
    language,
    theme::{palette, zoom},
};

const LABEL_SIZE: f32 = 11.;
const LABEL_HEIGHT: f32 = 14.;
/// Between the dot of a city and its name.
const LABEL_GAP: f32 = 7.;
const CITY_DOT: f32 = 3.;
const MAX_CITIES: usize = 60;
const LINE_WIDTH: f32 = 2.;
const AREA_OPACITY: f32 = 0.22;
const RULER_WIDTH: f32 = 120.;
const RULER_PLACE: f32 = 12.;

/// Where the map is in the window, and what of it.
pub type Drawn = Rc<Cell<Option<(Bounds<Pixels>, View)>>>;

type Paths = Vec<(Path, Hsla)>;

/// The lines and areas of the last time. The pointer moves far more often than the map, and
/// cutting a continent into triangles takes a while.
#[derive(Clone, Default)]
pub struct Drawing(Rc<RefCell<Option<Picture>>>);

struct Picture {
    map: Rc<Map>,
    bounds: Bounds<Pixels>,
    view: View,
    current: Option<usize>,
    /// Another theme has another one.
    land: Hsla,
    paths: Paths,
}

pub struct MapPlot {
    pub map: Rc<Map>,
    /// `None` shows everything.
    pub view: Option<View>,
    /// The selected row.
    pub current: Option<usize>,
    /// Where to say what has been drawn.
    pub drawn: Drawn,
    pub drawing: Drawing,
}

impl MapPlot {
    pub fn into_element(self) -> impl IntoElement {
        canvas(|_, _, _| (), move |bounds, (), window, cx| self.paint(bounds, window, cx)).size_full()
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let size = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        let view = self.view.map_or_else(|| self.map.view(size), |view| View { size, ..view });
        self.drawn.set(Some((bounds, view)));
        let has_world = self.map.ground == Ground::World;
        window.paint_quad(fill(bounds, if has_world { palette(cx).frame } else { palette(cx).island }));
        self.paint_paths(bounds, view, window, cx);
        if has_world {
            self.paint_cities(bounds, view, window, cx);
        }
        self.paint_points(bounds, view, window, cx);
        self.paint_ruler(bounds, view, window, cx);
    }

    fn color_of(&self, row: usize, cx: &App) -> Hsla {
        let is_current = self.current == Some(row);
        palette(cx).series[usize::from(is_current)]
    }

    fn paint_paths(&self, bounds: Bounds<Pixels>, view: View, window: &mut Window, cx: &App) {
        let mut drawing = self.drawing.0.borrow_mut();
        let land = palette(cx).island;
        let is_same = |drawn: &Picture| {
            Rc::ptr_eq(&drawn.map, &self.map)
                && (drawn.bounds, drawn.view, drawn.current, drawn.land) == (bounds, view, self.current, land)
        };
        if !drawing.as_ref().is_some_and(is_same) {
            let mut paths = if self.map.ground == Ground::World { world(bounds, view, cx) } else { Vec::new() };
            paths.extend(self.shapes(bounds, view, cx));
            *drawing = Some(Picture { map: self.map.clone(), bounds, view, current: self.current, land, paths });
        }
        for (path, color) in drawing.iter().flat_map(|drawn| &drawn.paths) {
            window.paint_path(path.clone(), *color);
        }
    }

    /// The lines and areas of the rows.
    fn shapes(&self, bounds: Bounds<Pixels>, view: View, cx: &App) -> Paths {
        let width = px(LINE_WIDTH * zoom(cx));
        let mut paths = Vec::new();
        for mark in &self.map.marks {
            let color = self.color_of(mark.row, cx);
            let (rings, lines) = match &mark.shape {
                Shape::Point(_) => continue,
                Shape::Line(line) => (Vec::new(), view.line(line, &mark.extent)),
                Shape::Area(rings) => {
                    let rings: Vec<_> = rings.iter().map(|ring| view.ring(ring, &mark.extent)).collect();
                    (rings.clone(), rings)
                }
            };
            let is_closed = !rings.is_empty();
            let inside = path(PathBuilder::fill(), &rings, true, bounds);
            paths.extend(inside.map(|path| (path, color.opacity(AREA_OPACITY))));
            paths.extend(path(PathBuilder::stroke(width), &lines, is_closed, bounds).map(|path| (path, color)));
        }
        paths
    }

    fn paint_points(&self, bounds: Bounds<Pixels>, view: View, window: &mut Window, cx: &App) {
        let points = self.map.marks.iter().filter_map(|mark| match &mark.shape {
            Shape::Point(at) => Some((mark.row, at)),
            _ => None,
        });
        let is_crowded = self.map.marks.len() > MANY_POINTS;
        let screen = view.extent();
        let circle = |pixel: Pixel, width: f32, color: Hsla, window: &mut Window| {
            let width = px(width * zoom(cx));
            let circle = Bounds::centered_at(place(pixel, bounds), size(width, width));
            window.paint_quad(fill(circle, color).corner_radii(width / 2.));
        };
        let dot = |row: usize, pixel: Pixel, window: &mut Window| {
            // A ring keeps it apart from what is behind it.
            circle(pixel, DOT + 4., palette(cx).island, window);
            circle(pixel, DOT, self.color_of(row, cx), window);
        };
        let mut selected = Vec::new();
        for (row, at) in points.filter(|(_, at)| screen.has(at)) {
            match self.current == Some(row) {
                true => selected.push((row, view.pixel(at))),
                false if is_crowded => {
                    circle(view.pixel(at), SMALL_DOT, self.color_of(row, cx).opacity(SMALL_DOT_OPACITY), window);
                }
                false => dot(row, view.pixel(at), window),
            }
        }
        // The others would cover it.
        for (row, pixel) in selected {
            dot(row, pixel, window);
        }
    }

    fn paint_cities(&self, bounds: Bounds<Pixels>, view: View, window: &mut Window, cx: &mut App) {
        let (zoom, colors) = (zoom(cx), palette(cx));
        let font_size = px(LABEL_SIZE * zoom);
        let (height, gap) = (LABEL_HEIGHT * zoom, LABEL_GAP * zoom);
        let is_korean = language::is_korean();
        let mut labels: Vec<Text> = Vec::new();
        // The important ones come first, and take the room from the others. The ruler has its own.
        let ruler =
            [0., view.size.1 - 2. * RULER_PLACE * zoom - height, (RULER_WIDTH + RULER_PLACE) * zoom, view.size.1];
        let mut taken = vec![ruler];
        for city in World::get().cities.iter().filter(|city| city.is_shown(&view)) {
            let name = if is_korean && !city.korean.is_empty() { city.korean } else { city.name };
            let name = SharedString::from(name);
            let (x, y) = view.pixel(&city.at);
            let width = measure_text_width(&name, font_size, window);
            let room = [x - gap, y - height / 2., x + gap + width, y + height / 2.];
            let overlaps =
                |other: &[f32; 4]| room[0] < other[2] && other[0] < room[2] && room[1] < other[3] && other[1] < room[3];
            if taken.iter().any(overlaps) {
                continue;
            }
            taken.push(room);
            let dot = Bounds::centered_at(place((x, y), bounds), size(px(CITY_DOT * zoom), px(CITY_DOT * zoom)));
            window.paint_quad(fill(dot, colors.text_faint).corner_radii(px(CITY_DOT * zoom / 2.)));
            labels.push(
                Text::new(name, point(px(x + gap), px(y - height / 2.)), colors.text_muted)
                    .font_size(font_size)
                    .align(TextAlign::Left),
            );
            if labels.len() == MAX_CITIES {
                break;
            }
        }
        PlotLabel::new(labels).paint(&bounds, window, cx);
    }

    /// Shows how far a round distance is.
    fn paint_ruler(&self, bounds: Bounds<Pixels>, view: View, window: &mut Window, cx: &mut App) {
        let (zoom, color) = (zoom(cx), palette(cx).text_muted);
        let (length, width) = self.map.ruler(&view, RULER_WIDTH * zoom);
        let text = match self.map.ground {
            Ground::World if length >= 1000. => format!("{} km", grouped((length / 1000.) as u64)),
            Ground::World => format!("{length} m"),
            Ground::Plane { .. } => length.to_string(),
        };
        let (left, bottom) = (RULER_PLACE * zoom, view.size.1 - RULER_PLACE * zoom);
        let line = Bounds::new(place((left, bottom), bounds), size(px(width), px(LINE_WIDTH * zoom)));
        window.paint_quad(fill(line, color));
        let label = Text::new(text, point(px(left), px(bottom - (LABEL_HEIGHT + 3.) * zoom)), color);
        PlotLabel::new(vec![label.font_size(px(LABEL_SIZE * zoom)).align(TextAlign::Left)]).paint(&bounds, window, cx);
    }
}

/// The land with its lakes and the borders between countries.
fn world(bounds: Bounds<Pixels>, view: View, cx: &App) -> Paths {
    let colors = palette(cx);
    let world = World::get();
    let rings = |outlines: &[Outline]| -> Vec<Vec<Pixel>> {
        outlines.iter().map(|outline| view.ring(&outline.points, &outline.extent)).collect()
    };
    let lines = |outlines: &[Outline]| -> Vec<Vec<Pixel>> {
        outlines.iter().flat_map(|outline| view.line(&outline.points, &outline.extent)).collect()
    };
    let thin = || PathBuilder::stroke(px(1.));
    let (land, lakes) = (rings(&world.land), rings(&world.lakes));
    let paths = [
        (path(PathBuilder::fill(), &land, true, bounds), colors.island),
        (path(PathBuilder::fill(), &lakes, true, bounds), colors.frame),
        (path(thin(), &lines(&world.borders), false, bounds), colors.control_edge),
        (path(thin(), &land, true, bounds), colors.control_edge),
    ];
    paths.into_iter().filter_map(|(path, color)| Some((path?, color))).collect()
}

/// One path of all these lines, or `None` if there is nothing to see.
fn path(mut path: PathBuilder, lines: &[Vec<Pixel>], is_closed: bool, bounds: Bounds<Pixels>) -> Option<Path> {
    let mut is_empty = true;
    for line in lines.iter().filter(|line| line.len() > 1) {
        path.move_to(place(line[0], bounds));
        for pixel in &line[1..] {
            path.line_to(place(*pixel, bounds));
        }
        if is_closed {
            path.close();
        }
        is_empty = false;
    }
    path.build().ok().filter(|_| !is_empty)
}

fn place((x, y): Pixel, bounds: Bounds<Pixels>) -> gpui_kit::Point<Pixels> {
    bounds.origin + point(px(x), px(y))
}
