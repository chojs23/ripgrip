//! Shows tables and the foreign keys between them as a picture that can be moved around.

use std::{
    collections::{BTreeSet, HashSet},
    path::Path,
    rc::Rc,
    sync::Arc,
};

use gpui_kit::{
    AnyElement, App, Bounds, Context, Div, Entity, EventEmitter, FillOptions, FillRule, FocusHandle, Focusable,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, PathStyle, PinchEvent, Pixels, Point, Role,
    ScrollEvent, SharedString, Subscription, Window,
    assets::IconName,
    base::TestSupportExt as _,
    canvas,
    component::{
        Sizable as _,
        button::Button,
        h_flex,
        menu::{ContextMenuExt as _, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    px,
};
use ripgrip_db::{
    Catalog, DataSource, DbObject, ObjectKind, TableKind,
    diagram::{self, Diagram, Line, MARK_WIDTH, PADDING, ROW_HEIGHT, Scope, TEXT_SIZE, TITLE_HEIGHT, TableBox},
};

use crate::{
    action::Action,
    clips,
    explorer::emit_from,
    files::choose_new_file,
    language::{counted, tr},
    theme::{Palette, code_font, palette},
    widgets::{icon_button, opens_menu, small_text, spoken, toggle_button, toolbar, toolbar_separator},
    workspace::Workspace,
};

const MIN_ZOOM: f32 = 0.05;
const MAX_ZOOM: f32 = 3.;
/// Below this, nobody can read the columns. Leaving them out keeps hundreds of tables fast.
const ROWS_FROM: f32 = 0.4;
/// Around the diagram when all of it is shown.
const MARGIN: f32 = 24.;
/// A name can still be read in this size.
const SMALLEST_TITLE: f32 = 9.;

pub struct DiagramTab {
    pub source: DataSource,
    pub scope: Scope,
    diagram: Rc<Diagram>,
    /// The structure that the diagram was made from.
    catalog: Option<Arc<Catalog>>,
    keys_only: bool,
    /// Where the diagram starts, from the corner of the view.
    offset: Point<f32>,
    zoom: f32,
    /// Where the view is in the window. Only drawing it tells.
    bounds: Bounds<Pixels>,
    /// Show the whole diagram as soon as the size of the view is known.
    wants_fit: bool,
    selected: Option<usize>,
    drag: Option<Drag>,
    workspace: Entity<Workspace>,
    focus: FocusHandle,
    _workspace_changed: Subscription,
}

/// The mouse moves the whole diagram, or one of the boxes.
#[derive(Debug, Clone, Copy)]
struct Drag {
    table: Option<usize>,
    last: Point<Pixels>,
}

impl EventEmitter<Action> for DiagramTab {}

impl Focusable for DiagramTab {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl DiagramTab {
    pub fn new(workspace: &Entity<Workspace>, source: DataSource, scope: Scope, cx: &mut Context<Self>) -> Self {
        let mut tab = Self {
            source,
            scope,
            diagram: Rc::default(),
            catalog: None,
            keys_only: false,
            offset: Point::default(),
            zoom: 1.,
            bounds: Bounds::default(),
            wants_fit: true,
            selected: None,
            drag: None,
            workspace: workspace.clone(),
            focus: cx.focus_handle(),
            _workspace_changed: cx.observe(workspace, |tab, _, cx| tab.follow(cx)),
        };
        tab.follow(cx);
        tab
    }

    /// Reads the structure again. The diagram follows when it is there.
    pub fn reload(&self, cx: &mut Context<Self>) {
        self.workspace.update(cx, |workspace, cx| workspace.refresh(self.source.id, cx));
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let workspace = self.workspace.read(cx);
        if let Some(source) = workspace.source(self.source.id) {
            self.source = source.clone();
        }
        // While it is loaded again, there can be none.
        let catalog = workspace.shared_catalog(self.source.id);
        if catalog.is_some() && catalog != self.catalog {
            self.catalog = catalog;
            self.draw_again(cx);
        }
    }

    fn draw_again(&mut self, cx: &mut Context<Self>) {
        let Some(catalog) = &self.catalog else { return };
        let mut diagram = Diagram::new(catalog, &self.scope, self.keys_only);
        diagram.keep_places(&self.diagram);
        let brief: BTreeSet<_> = {
            let brief: HashSet<_> = catalog.brief_tables().map(|(schema, table)| (&schema.name, &table.name)).collect();
            let shown = diagram.boxes.iter().filter(|own| brief.contains(&(&own.schema, &own.table)));
            shown.map(|own| (own.schema.clone(), own.table.clone())).collect()
        };
        self.workspace.read(cx).look_closer(self.source.id, brief);
        self.diagram = Rc::new(diagram);
        self.selected = None;
        // There was nothing to show until now.
        if self.wants_fit {
            self.fit(cx);
        }
        cx.notify();
    }

    fn set_keys_only(&mut self, keys_only: bool, cx: &mut Context<Self>) {
        self.keys_only = keys_only;
        self.draw_again(cx);
        self.fit(cx);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        Rc::make_mut(&mut self.diagram).arrange();
        self.fit(cx);
    }

    fn save_as(&mut self, ending: &str, write: fn(&Diagram) -> String, window: &mut Window, cx: &mut Context<Self>) {
        let (Scope::Schema(name) | Scope::Table { table: name, .. }) = &self.scope;
        let name = format!("{name} Diagram.{ending}");
        choose_new_file(&name, window, cx, move |tab, path, _, cx| tab.export(&path, &write(&tab.diagram), cx));
    }

    fn export(&self, path: &Path, text: &str, cx: &mut Context<Self>) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        cx.emit(match std::fs::write(path, text) {
            Ok(()) => Action::info(tr!("Diagram written to {name}", name)),
            Err(error) => Action::error(format!("{name}: {error}")),
        });
    }

    // ------------------------------------------------------------------------
    // Moving and zooming
    // ------------------------------------------------------------------------

    fn view_size(&self) -> (f32, f32) {
        (self.bounds.size.width.into(), self.bounds.size.height.into())
    }

    /// Shows everything, but nothing larger than it is.
    fn fit(&mut self, cx: &mut Context<Self>) {
        let (view, (corner, size)) = (self.view_size(), self.diagram.extent());
        self.wants_fit = view.0 <= 0. || size.0 <= 0.;
        if self.wants_fit {
            return;
        }
        let room = |view: f32, size: f32| (view - 2. * MARGIN).max(1.) / size;
        self.zoom = room(view.0, size.0).min(room(view.1, size.1)).clamp(MIN_ZOOM, 1.);
        let middle = |view: f32, size: f32, corner: f32| (view - size * self.zoom) / 2. - corner * self.zoom;
        self.offset = Point { x: middle(view.0, size.0, corner.x), y: middle(view.1, size.1, corner.y) };
        cx.notify();
    }

    /// Zooms around a point of the window, which stays where it is.
    fn zoom_at(&mut self, centre: Point<Pixels>, factor: f32, cx: &mut Context<Self>) {
        let zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let centre = centre - self.bounds.origin;
        let keep = |centre: Pixels, offset: f32| f32::from(centre) - (f32::from(centre) - offset) * zoom / self.zoom;
        self.offset = Point { x: keep(centre.x, self.offset.x), y: keep(centre.y, self.offset.y) };
        self.zoom = zoom;
        cx.notify();
    }

    fn on_scroll(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(window.line_height());
        if event.modifiers.secondary(cx) {
            let factor = (f32::from(delta.y) / 300.).exp();
            return self.zoom_at(event.position, factor, cx);
        }
        self.offset = Point { x: self.offset.x + f32::from(delta.x), y: self.offset.y + f32::from(delta.y) };
        cx.notify();
    }

    fn press(&mut self, table: Option<usize>, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.focus.focus(window, cx);
        self.selected = table;
        self.drag = Some(Drag { table, last: event.position });
        if let Some(table) = table.filter(|_| event.click_count == 2) {
            self.drag = None;
            cx.emit(self.open(table));
        }
        cx.notify();
    }

    fn drag_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = &mut self.drag else { return };
        let moved = position - drag.last;
        let (x, y) = (f32::from(moved.x), f32::from(moved.y));
        drag.last = position;
        match drag.table {
            _ if x == 0. && y == 0. => return,
            None => self.offset = Point { x: self.offset.x + x, y: self.offset.y + y },
            Some(index) => {
                let table = &self.diagram.boxes[index];
                let place = (table.x + x / self.zoom, table.y + y / self.zoom);
                Rc::make_mut(&mut self.diagram).move_box(index, place.0, place.1);
            }
        }
        cx.notify();
    }

    fn object(&self, index: usize) -> DbObject {
        let TableBox { schema, table, .. } = &self.diagram.boxes[index];
        DbObject { schema: schema.clone(), name: table.clone(), kind: ObjectKind::Table(TableKind::Table) }
    }

    fn open(&self, index: usize) -> Action {
        let DbObject { schema, name: table, .. } = self.object(index);
        Action::OpenTable { source: self.source.id, schema, table, filter: None }
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn controls(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let has_tables = !self.diagram.boxes.is_empty();
        let zoom = |icon, label, factor: f32, cx: &mut Context<Self>| {
            icon_button(icon, label, has_tables, cx)
                .on_click(cx.listener(move |tab, _, _, cx| tab.zoom_at(tab.bounds.center(), factor, cx)))
        };
        let smaller = zoom(IconName::ZoomOut, tr!("Zoom Out"), 1. / 1.25, cx);
        let larger = zoom(IconName::ZoomIn, tr!("Zoom In"), 1.25, cx);
        let actual = Button::new("actual").label(format!("{:.0}%", self.zoom * 100.)).small();
        let actual = actual.accessibility_label(tr!("Actual Size")).on_click(cx.listener(|tab, _, _, cx| {
            let factor = 1. / tab.zoom;
            tab.zoom_at(tab.bounds.center(), factor, cx);
        }));
        let fit = icon_button(IconName::Maximize, tr!("Show All"), has_tables, cx)
            .on_click(cx.listener(|tab, _, _, cx| tab.fit(cx)));
        let arrange = icon_button(IconName::Workflow, tr!("Arrange Again"), has_tables, cx)
            .on_click(cx.listener(|tab, _, _, cx| tab.arrange(cx)));
        let keys = toggle_button(IconName::KeyRound, tr!("Show Only Keys"), self.keys_only, cx)
            .on_click(cx.listener(|tab, _, _, cx| tab.set_keys_only(!tab.keys_only, cx)));
        let (tables, keys_found) = (self.diagram.boxes.len(), self.diagram.links.len());
        let count = tr!("{one}, {other}", one = counted(tables, "table"), other = counted(keys_found, "foreign key"));
        toolbar(cx)
            .child(smaller)
            .child(actual)
            .child(larger)
            .child(fit)
            .child(toolbar_separator(cx))
            .child(arrange)
            .child(keys)
            .child(self.export_button(has_tables, cx))
            .child(div().flex_1())
            .child(div().px(px(8.)).child(small_text(count, colors.text_muted)))
    }

    fn export_button(&self, has_tables: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let button = icon_button(IconName::Download, tr!("Save or Copy Diagram"), has_tables, cx);
        let view = cx.weak_entity();
        opens_menu(button, move |menu, _, _| {
            let item = |label: &'static str, run: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                let view = view.clone();
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = view.update(cx, |tab, cx| run(tab, window, cx));
                })
            };
            menu.item(item(tr!("Save as SVG…"), |tab, window, cx| tab.save_as("svg", Diagram::to_svg, window, cx)))
                .item(item(tr!("Save as Mermaid…"), |tab, window, cx| {
                    tab.save_as("mmd", Diagram::to_mermaid, window, cx)
                }))
                .separator()
                .item(item(tr!("Copy as Mermaid"), |tab, _, cx| {
                    clips::copy(tab.diagram.to_mermaid(), cx);
                    cx.emit(Action::info(tr!("Diagram copied as Mermaid").to_owned()));
                }))
        })
    }

    fn is_visible(&self, table: &TableBox) -> bool {
        let (width, height) = self.view_size();
        let (x, y) = (self.offset.x + table.x * self.zoom, self.offset.y + table.y * self.zoom);
        x < width && y < height && x + table.width * self.zoom > 0. && y + table.height * self.zoom > 0.
    }

    fn table(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let (zoom, table) = (self.zoom, &self.diagram.boxes[index]);
        let scaled = |size: f32| px(size * zoom);
        let has_rows = zoom >= ROWS_FROM;
        let title_size = if has_rows { TEXT_SIZE * zoom } else { (TEXT_SIZE * zoom).max(SMALLEST_TITLE) };
        let has_title = table.height * zoom >= title_size && table.width * zoom >= 3. * title_size;
        let title = h_flex()
            .w_full()
            // From afar, the name takes the place of the columns.
            .map(|title| if has_rows { title.h(scaled(TITLE_HEIGHT)).flex_none() } else { title.flex_1().min_h_0() })
            .px(scaled(PADDING))
            .bg(colors.selected)
            .text_size(px(title_size))
            .line_height(px(title_size * 1.5))
            .when(has_title, |title| title.child(div().truncate().child(table.title.clone())));
        let rows = table.rows.iter().filter(|_| has_rows).map(|row| {
            let (name, type_name) = row.labels();
            let mark = match (row.is_primary, row.is_foreign) {
                (true, _) => Some(("PK", colors.warning)),
                (_, true) => Some(("FK", colors.link)),
                _ => None,
            };
            let mark_text = mark.map(|(text, color)| div().text_size(scaled(9.)).text_color(color).child(text));
            h_flex()
                .w_full()
                .h(scaled(ROW_HEIGHT))
                .flex_none()
                .px(scaled(PADDING))
                .whitespace_nowrap()
                .child(div().w(scaled(MARK_WIDTH)).flex_none().children(mark_text))
                .child(div().flex_1().child(name))
                .child(div().text_color(colors.text_muted).child(type_name))
        });
        let is_selected = self.selected == Some(index);
        let (source, object, open) = (self.source.id, self.object(index), self.open(index));
        let emit = emit_from(cx.weak_entity());
        v_flex()
            .id(("table", index))
            .role(Role::ListItem)
            .aria_label(SharedString::from(table.title.clone()))
            .test_support()
            .absolute()
            .left(px(self.offset.x + table.x * zoom))
            .top(px(self.offset.y + table.y * zoom))
            .w(scaled(table.width))
            .h(scaled(table.height))
            .overflow_hidden()
            .rounded(scaled(6.))
            .border_1()
            .border_color(if is_selected { colors.accent } else { colors.control_edge })
            .bg(colors.surface)
            .font_family(code_font(cx))
            .text_size(scaled(TEXT_SIZE))
            .line_height(scaled(ROW_HEIGHT))
            .text_color(colors.text)
            .child(title)
            .children(rows)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |tab, event, window, cx| tab.press(Some(index), event, window, cx)),
            )
            .context_menu(move |menu, _, _| {
                let item = |label: &'static str, action: Action| {
                    let emit = emit.clone();
                    PopupMenuItem::new(label).on_click(move |_, _, cx| emit(action.clone(), cx))
                };
                let (schema, table) = (object.schema.clone(), Some(object.name.clone()));
                menu.item(item(tr!("Open Data"), open.clone()))
                    .item(item(tr!("Show DDL"), Action::ShowDdl { source, object: object.clone(), column: None }))
                    .item(item(tr!("Show Diagram"), Action::ShowDiagram { source, schema, table }))
            })
            .into_any_element()
    }

    /// Draws the lines, and follows the mouse and the size of the view.
    fn lines(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (tab, known) = (cx.weak_entity(), self.bounds);
        let measure = move |bounds: Bounds<Pixels>, _: &mut Window, cx: &mut App| {
            if bounds != known {
                // The tab is being drawn right now.
                cx.defer(move |cx| {
                    let _ = tab.update(cx, |tab, cx| {
                        tab.bounds = bounds;
                        if tab.wants_fit {
                            tab.fit(cx);
                        }
                        cx.notify();
                    });
                });
            }
        };
        let (diagram, selected, offset, zoom) = (self.diagram.clone(), self.selected, self.offset, self.zoom);
        let (tab, is_dragging) = (cx.weak_entity(), self.drag.is_some());
        let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, cx: &mut App| {
            let colors = palette(cx);
            let origin = Point { x: f32::from(bounds.origin.x) + offset.x, y: f32::from(bounds.origin.y) + offset.y };
            let is_marked = |link: &&diagram::Link| selected.is_some_and(|at| link.from.0 == at || link.to.0 == at);
            let lines = |marked: bool| {
                let links = diagram.links.iter().filter(move |link| is_marked(link) == marked);
                links.map(|link| (diagram.line(link), link.is_virtual)).collect::<Vec<_>>()
            };
            // The marked ones last, so that no other line is drawn over them.
            paint_lines(&lines(false), origin, zoom, 1.2, colors.text_faint, bounds, window);
            paint_lines(&lines(true), origin, zoom, 1.8, colors.link, bounds, window);
            if !is_dragging {
                return;
            }
            // A fast mouse leaves the box, and even the view, before the next frame.
            let moving = tab.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase.bubble() {
                    let _ = moving.update(cx, |tab, cx| match event.pressed_button {
                        Some(MouseButton::Left) => tab.drag_to(event.position, cx),
                        _ => tab.drag = None,
                    });
                }
            });
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase.bubble() {
                    let _ = tab.update(cx, |tab, cx| {
                        tab.drag = None;
                        cx.notify();
                    });
                }
            });
        };
        canvas(measure, paint).absolute().size_full()
    }
}

/// Draws all lines of one colour at once, which is much faster than one by one. Those of virtual keys are dashed.
fn paint_lines(
    lines: &[(Line, bool)],
    origin: Point<f32>,
    zoom: f32,
    width: f32,
    color: gpui_kit::Hsla,
    view: Bounds<Pixels>,
    window: &mut Window,
) {
    let place = |point: diagram::Point| Point { x: px(origin.x + point.x * zoom), y: px(origin.y + point.y * zoom) };
    let is_visible = |(line, _): &&(Line, bool)| {
        let points = || line.points.iter().map(|point| place(*point));
        // Some of the curves reach further out than their points.
        let reach = px(60. + 400. * zoom);
        points().any(|point| point.x > view.left() - reach)
            && points().any(|point| point.x < view.right() + reach)
            && points().any(|point| point.y > view.top() - reach)
            && points().any(|point| point.y < view.bottom() + reach)
    };
    let stroke = || PathBuilder::stroke(px((width * zoom.sqrt()).max(0.7)));
    let (mut solid, mut dashed) = (stroke(), stroke().dash_array(&[px(5. * zoom), px(4. * zoom)]));
    // With the other rule, two arrows at the same column would leave a hole.
    let fill = FillOptions { fill_rule: FillRule::NonZero };
    let mut ends = PathBuilder::fill().with_style(PathStyle::Fill(fill));
    let mut count = 0;
    for (line, is_virtual) in lines.iter().filter(is_visible) {
        count += 1;
        let curves = if *is_virtual { &mut dashed } else { &mut solid };
        curves.move_to(place(line.points[0]));
        for [a, b, to] in line.curves() {
            curves.cubic_bezier_to(place(to), place(a), place(b));
        }
        let (tip, end) = (place(line.tip), place(line.points[line.points.len() - 1]));
        let half = px(diagram::ARROW / 2. * zoom);
        ends.move_to(tip);
        ends.line_to(Point { x: end.x, y: end.y - half });
        ends.line_to(Point { x: end.x, y: end.y + half });
        ends.close();
    }
    if count == 0 {
        return;
    }
    for path in [solid.build(), dashed.build(), ends.build()].into_iter().flatten() {
        window.paint_path(path, color);
    }
}

fn hint(text: &'static str, colors: &Palette) -> Div {
    h_flex().size_full().justify_center().text_color(colors.text_muted).child(spoken(text))
}

impl Render for DiagramTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let tables: Vec<AnyElement> = (0..self.diagram.boxes.len())
            .filter(|&index| self.is_visible(&self.diagram.boxes[index]))
            .map(|index| self.table(index, cx))
            .collect();
        let view = div()
            .id("diagram")
            .relative()
            .size_full()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, cx.listener(|tab, event, window, cx| tab.press(None, event, window, cx)))
            .on_scroll(cx.listener(Self::on_scroll))
            .on_pinch(cx.listener(|tab, event: &PinchEvent, _, cx| tab.zoom_at(event.position, 1. + event.delta, cx)))
            .child(self.lines(cx))
            .children(tables)
            .when(self.diagram.boxes.is_empty(), |view| view.child(hint(tr!("There are no tables"), &colors)));
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .child(self.controls(cx))
            .child(div().flex_1().min_h_0().w_full().child(view))
    }
}
