//! Shows the rows of a grid on a map.

mod plot;

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Context, Div, Entity, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent,
    Pixels, Point, ScrollEvent, SharedString, Window, anchored,
    assets::IconName,
    base::TestSupportExt as _,
    component::{button::Button, h_flex, v_flex},
    deferred, div, point,
    prelude::*,
    px,
};
use ripgrip_db::{
    Column, Value,
    map::{Ground, Map, Place, View, places},
};

use crate::{
    chart::loaded_rows,
    grid::{Grid, GridModel as _},
    language::{counted, tr},
    table_data::TableData,
    theme::{SMALL_TEXT, TEXT, TOOLBAR_HEIGHT, code_font, dp, palette},
    widgets::{choice_from, icon_button, small_text, speaks, toggle_button},
};
use plot::{Drawing, Drawn, MapPlot};

/// How far the pointer may be away from a shape.
const REACH: f32 = 10.;
/// A hand is never completely still during a click.
const CLICK_REACH: f32 = 4.;
const ZOOM_STEP: f64 = 2.;
/// So many pixels of the wheel make everything twice as large.
const WHEEL_STEP: f64 = 160.;
const LINE_HEIGHT: Pixels = px(20.);
/// More columns make a box that covers the map.
const MAX_COLUMNS: usize = 8;

pub struct MapView {
    grid: Entity<Grid<TableData>>,
    places: Vec<Place>,
    shown: Option<ShownMap>,
    map: Option<Rc<Map>>,
    /// What the map does not show.
    note: SharedString,
    /// Where the map was on the screen the last time, as the mouse needs that.
    drawn: Drawn,
    drawing: Drawing,
    /// The shape under the pointer.
    hovered: Option<(usize, Point<Pixels>)>,
    drag: Option<Drag>,
}

/// What the user has chosen, and the columns that this is about.
#[derive(Clone)]
pub struct ShownMap {
    columns: Vec<Column>,
    place: Place,
    is_swapped: bool,
    /// Until the user moves the map, it shows all rows.
    view: Option<View>,
}

struct Drag {
    start: Point<Pixels>,
    view: View,
    has_moved: bool,
}

impl MapView {
    pub fn new(grid: Entity<Grid<TableData>>) -> Self {
        Self {
            grid,
            places: Vec::new(),
            shown: None,
            map: None,
            note: SharedString::default(),
            drawn: Rc::default(),
            drawing: Drawing::default(),
            hovered: None,
            drag: None,
        }
    }

    pub fn shown(&self) -> Option<&ShownMap> {
        self.shown.as_ref()
    }

    pub fn show(&mut self, map: ShownMap) {
        self.shown = Some(map);
    }

    /// Whether any column says where the rows are.
    pub fn look_for_places(&mut self, cx: &App) -> bool {
        let data = self.grid.read(cx).model(cx);
        let rows: Vec<&[Value]> = data.shown_rows().collect();
        self.places = places(data.columns(), &rows);
        !self.places.is_empty()
    }

    /// Draws the rows that the grid has now.
    pub fn follow(&mut self, cx: &mut Context<Self>) {
        let data = self.grid.read(cx).model(cx);
        let is_outdated = |shown: &ShownMap| shown.columns != data.columns() || !self.places.contains(&shown.place);
        if self.shown.as_ref().is_none_or(is_outdated) {
            let columns = data.columns().to_vec();
            self.shown =
                self.places.first().map(|place| ShownMap { columns, place: *place, is_swapped: false, view: None });
        }
        let Some(shown) = &self.shown else { return };
        let rows: Vec<&[Value]> = data.shown_rows().collect();
        let map = Map::new(data.columns(), &rows, shown.place, shown.is_swapped);

        let mut notes = Vec::new();
        if let Some(Ground::Plane { srid: Some(srid), .. }) = map.as_ref().map(|map| map.ground) {
            notes.push(tr!("Where the coordinate system {srid} is in the world is not known here", srid));
        }
        if let Some(left_out) = map.as_ref().map(|map| map.left_out).filter(|count| *count > 0) {
            notes.push(tr!("{rows} without a place", rows = counted(left_out, "row")));
        }
        notes.extend(loaded_rows(data));
        self.note = notes.join(" · ").into();
        // Selecting a row leaves the map as it is.
        if self.map.as_deref() != map.as_ref() {
            self.map = map.map(Rc::new);
            self.hovered = None;
        }
        cx.notify();
    }

    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut ShownMap)) {
        if let Some(shown) = &mut self.shown {
            change(shown);
            shown.view = None;
        }
        self.follow(cx);
    }

    // ------------------------------------------------------------------------
    // Moving around
    // ------------------------------------------------------------------------

    fn go_to(&mut self, view: Option<View>, cx: &mut Context<Self>) {
        if let Some(shown) = &mut self.shown {
            shown.view = view;
        }
        self.hovered = None;
        cx.notify();
    }

    /// Without a position, the middle stays where it is.
    fn zoom(&mut self, factor: f64, position: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let (Some(map), Some((bounds, view))) = (&self.map, self.drawn.get()) else { return };
        let position = position.unwrap_or(bounds.center()) - bounds.origin;
        let view = map.zoomed(&view, factor, (position.x.as_f32(), position.y.as_f32()));
        // Two turns of the wheel can come before the next picture.
        self.drawn.set(Some((bounds, view)));
        self.go_to(Some(view), cx);
    }

    fn on_wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let turned = f64::from(event.delta.pixel_delta(LINE_HEIGHT).y.as_f32());
        self.zoom((turned / WHEEL_STEP).exp2(), Some(event.position), cx);
        cx.stop_propagation();
    }

    fn on_pinch(&mut self, event: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom(f64::from(1. + event.delta), Some(event.position), cx);
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, view)) = self.drawn.get() {
            self.drag = Some(Drag { start: event.position, view, has_moved: false });
            cx.notify();
        }
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((bounds, view)) = self.drawn.get() else { return };
        if let Some(drag) = self.drag.as_mut().filter(|_| event.dragging()) {
            let by = event.position - drag.start;
            let by = (by.x.as_f32(), by.y.as_f32());
            drag.has_moved |= by.0.hypot(by.1) > CLICK_REACH;
            if drag.has_moved {
                let view = drag.view.moved(by);
                self.go_to(Some(view), cx);
            }
            return;
        }
        let position = event.position - bounds.origin;
        let pixel = (position.x.as_f32(), position.y.as_f32());
        let found = self.map.as_ref().and_then(|map| map.find(&view, pixel, REACH));
        let hovered = found.map(|mark| (mark, event.position));
        if hovered != self.hovered {
            self.hovered = hovered;
            cx.notify();
        }
    }

    /// A click selects the row, so that it is easy to find in the table.
    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else { return };
        let (Some((mark, _)), Some(map), Some(shown)) = (self.hovered, &self.map, &self.shown) else {
            return cx.notify();
        };
        if !drag.has_moved {
            let row = map.marks[mark].row;
            let column = (0..shown.columns.len()).find(|column| !shown.place.uses(*column)).unwrap_or(0);
            self.grid.update(cx, |grid, cx| grid.show(row, column, cx));
        }
        cx.notify();
    }

    // ------------------------------------------------------------------------
    // What to draw
    // ------------------------------------------------------------------------

    fn controls(&self, shown: &ShownMap, map: Option<&Map>, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let rows = map.map(|map| {
            let mut rows: Vec<usize> = map.marks.iter().map(|mark| mark.row).collect();
            rows.dedup();
            tr!("{rows} on the map", rows = counted(rows.len(), "row"))
        });
        let view = cx.weak_entity();
        let columns = shown.columns.clone();
        let name = move |place| match place {
            Place::Shape(column) => columns[column].name.clone().into(),
            Place::Degrees { latitude, longitude } => {
                format!("{}, {}", columns[latitude].name, columns[longitude].name).into()
            }
        };
        let place = choice_from(
            Button::new("place").accessibility_label(tr!("Columns with the place")),
            self.places.clone(),
            shown.place,
            name,
            move |place, _, cx| {
                let _ = view.update(cx, |view, cx| view.change(cx, |shown| shown.place = place));
            },
        );
        let swap = toggle_button(IconName::ArrowLeftRight, tr!("Swap Latitude and Longitude"), shown.is_swapped, cx)
            .on_click(cx.listener(|view, _, _, cx| view.change(cx, |shown| shown.is_swapped ^= true)));
        let has_map = map.is_some();
        let closer = icon_button(IconName::ZoomIn, tr!("Zoom In"), has_map, cx)
            .on_click(cx.listener(|view, _, _, cx| view.zoom(ZOOM_STEP, None, cx)));
        let farther = icon_button(IconName::ZoomOut, tr!("Zoom Out"), has_map, cx)
            .on_click(cx.listener(|view, _, _, cx| view.zoom(1. / ZOOM_STEP, None, cx)));
        let all = icon_button(IconName::Maximize, tr!("Show All"), has_map && shown.view.is_some(), cx)
            .on_click(cx.listener(|view, _, _, cx| view.go_to(None, cx)));
        h_flex()
            .w_full()
            .min_h(TOOLBAR_HEIGHT)
            .flex_none()
            .px(dp(8.))
            .gap(dp(4.))
            .border_b_1()
            .border_color(colors.border)
            .text_size(SMALL_TEXT)
            .child(place)
            .when(matches!(shown.place, Place::Shape(_)), |bar| bar.child(swap))
            .children(rows.map(|rows| small_text(rows, colors.text).ml(dp(6.))))
            .child(small_text(self.note.clone(), colors.text_muted).flex_1().min_w_0().truncate().px(dp(8.)))
            .child(closer)
            .child(farther)
            .child(all)
    }

    /// What is in the row under the pointer.
    fn details(&self, map: &Map, shown: &ShownMap, cx: &App) -> Option<AnyElement> {
        let (mark, position) = self.hovered.filter(|_| self.drag.is_none())?;
        let (colors, grid) = (palette(cx), self.grid.read(cx));
        let row = map.marks.get(mark)?.row;
        let columns = (0..shown.columns.len()).filter(|column| !shown.place.uses(*column)).take(MAX_COLUMNS);
        let values = columns.map(|column| {
            let (value, is_value) = grid.text(row, column, cx);
            let color = if is_value { colors.text } else { colors.text_faint };
            let name = div().flex_none().text_color(colors.text_muted).child(shown.columns[column].name.clone());
            let value = div().min_w_0().truncate().font_family(code_font(cx)).text_color(color).child(value);
            h_flex().gap(dp(12.)).justify_between().child(name).child(value)
        });
        let content = v_flex()
            .max_w(dp(360.))
            .px(dp(10.))
            .py(dp(6.))
            .gap(dp(2.))
            .rounded(dp(6.))
            .border_1()
            .border_color(colors.control_edge)
            .bg(colors.popup)
            .shadow_md()
            .text_size(SMALL_TEXT)
            .child(div().text_size(TEXT).child(tr!("Row {number}", number = row + 1)))
            .children(values);
        let next_to_pointer = point(px(14.), px(14.));
        let box_ = anchored().position(position + next_to_pointer).snap_to_window_with_margin(px(8.)).child(content);
        Some(deferred(box_).into_any_element())
    }
}

impl Render for MapView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(shown) = self.shown.clone() else { return div() };
        let map = self.map.clone();
        let content = v_flex().size_full().child(self.controls(&shown, map.as_deref(), cx));
        let Some(map) = map else {
            let nothing = small_text(tr!("No row has a place"), palette(cx).text_muted);
            return content.child(h_flex().flex_1().justify_center().child(nothing));
        };
        let current = self.grid.read(cx).current(cx).map(|(row, _)| row);
        let (drawn, drawing) = (self.drawn.clone(), self.drawing.clone());
        let plot = MapPlot { map: map.clone(), view: shown.view, current, drawn, drawing };
        let details = self.details(&map, &shown, cx);
        let is_dragged = self.drag.as_ref().is_some_and(|drag| drag.has_moved);
        let area = speaks(div().id("map"), tr!("Map"))
            .test_support()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .map(|area| match (is_dragged, self.hovered) {
                (true, _) => area.cursor_grabbing(),
                (false, Some(_)) => area.cursor_pointer(),
                (false, None) => area.cursor_grab(),
            })
            .on_scroll(cx.listener(Self::on_wheel))
            .on_pinch(cx.listener(Self::on_pinch))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|view, _, _, _| view.drag = None))
            .on_hover(cx.listener(|view, is_inside, _, cx| {
                if !is_inside && view.hovered.take().is_some() {
                    cx.notify();
                }
            }))
            .child(plot.into_element())
            .children(details);
        content.child(area)
    }
}
