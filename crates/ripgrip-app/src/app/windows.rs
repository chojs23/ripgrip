//! Windows next to the main one, for tabs that the user has taken out of it.
//!
//! Each window has its own tabs. A tab cannot go to another window as it is, because fields and
//! editors belong to the window that they were made in. So it closes in one, and opens in the
//! other from what is saved about it. A result of a query is made again from its rows.

use std::path::PathBuf;

use gpui_kit::{
    AnyWindowHandle, App, Bounds, Context, Entity, EntityId, Global, MouseUpEvent, Pixels, Point, Size, WeakEntity,
    Window, point, prelude::*, px, size,
};
use ripgrip_db::{DataSource, Panel, SavedGroup, SavedLayout, SavedTab, SavedTabs, SavedWindow, Store, TabContent};

use crate::{
    app::{MainWindow, Shared, groups::OpenTab, paths::Waiting, tab::Tab, tab_area::Held, window_options},
    explorer::Spot,
    language::{self, tr},
    result_tab::ResultTab,
    tasks::{LongTask, Origin, Tasks},
    widgets::Question,
};

/// What the windows know about each other. A window cannot look into another one at any time,
/// as that one may be at work. So each leaves here what it shows.
#[derive(Default)]
pub struct Windows {
    list: Vec<OpenWindow>,
    /// The app ends, and closes its windows one by one. The file about them stays as it is.
    ending: bool,
    /// What the user has opened lately in any window, the last one first.
    recent: Vec<SavedTab>,
    /// What the file says.
    saved: SavedTabs,
}

const MAX_RECENT: usize = 50;

impl Global for Windows {}

#[derive(Clone)]
struct OpenWindow {
    handle: AnyWindowHandle,
    app: WeakEntity<MainWindow>,
    is_main: bool,
    saved: SavedWindow,
}

type Other = (AnyWindowHandle, WeakEntity<MainWindow>);

/// Where a tab goes that leaves its window.
#[derive(Clone)]
enum Goal {
    /// Without a size, the window finds a place by itself.
    NewWindow([f32; 4]),
    Window(Other),
}

const NEW_WINDOW: Size<Pixels> = size(px(1000.), px(700.));

impl Windows {
    pub fn add(app: &MainWindow, entity: WeakEntity<MainWindow>, bounds: Bounds<Pixels>, cx: &mut App) {
        let saved = SavedWindow { bounds: numbers(bounds), layout: SavedLayout::default() };
        let window = OpenWindow { handle: app.handle, app: entity, is_main: app.is_main, saved };
        cx.default_global::<Self>().list.push(window);
    }

    fn change(handle: AnyWindowHandle, cx: &mut App, change: impl FnOnce(&mut SavedWindow)) {
        if let Some(window) = cx.default_global::<Self>().list.iter_mut().find(|window| window.handle == handle) {
            change(&mut window.saved);
        }
    }

    pub fn others(handle: AnyWindowHandle, cx: &App) -> Vec<Other> {
        let windows = cx.try_global::<Self>().into_iter().flat_map(|windows| &windows.list);
        windows.filter(|window| window.handle != handle).map(|window| (window.handle, window.app.clone())).collect()
    }

    fn main(cx: &App) -> Option<Other> {
        let main = cx.try_global::<Self>()?.list.iter().find(|window| window.is_main)?;
        Some((main.handle, main.app.clone()))
    }

    /// The window that the user is in, or else the main one.
    pub fn in_front(cx: &App) -> Option<AnyWindowHandle> {
        let (list, active) = (&cx.try_global::<Self>()?.list, cx.active_window());
        let is_active = |window: &&OpenWindow| Some(window.handle) == active;
        list.iter().find(is_active).or_else(|| list.iter().find(|window| window.is_main)).map(|window| window.handle)
    }

    /// The other window that has a tab for this.
    fn showing(handle: AnyWindowHandle, wanted: &SavedTab, cx: &App) -> Option<Other> {
        let mut windows = cx.try_global::<Self>()?.list.iter().filter(|window| window.handle != handle);
        let window = windows.find(|window| window.saved.layout.tabs().iter().any(|tab| tab.is_same_as(wanted)))?;
        Some((window.handle, window.app.clone()))
    }

    /// Those that have a tab in any window.
    pub fn files(cx: &App) -> Vec<PathBuf> {
        let windows = cx.try_global::<Self>().into_iter().flat_map(|windows| &windows.list);
        let tabs = windows.flat_map(|window| window.saved.layout.tabs());
        let files = tabs.into_iter().filter_map(|tab| match &tab.content {
            TabContent::File(path) | TabContent::Csv { path, .. } => Some(path.clone()),
            _ => None,
        });
        files.collect()
    }

    pub fn recent(cx: &App) -> &[SavedTab] {
        cx.try_global::<Self>().map(|windows| &*windows.recent).unwrap_or_default()
    }

    /// Takes over the list of the last run.
    pub fn remember(recent: Vec<SavedTab>, cx: &mut App) {
        cx.default_global::<Self>().recent = recent;
    }

    pub fn change_recent(cx: &mut App, change: impl Fn(&mut SavedTab)) {
        cx.default_global::<Self>().recent.iter_mut().for_each(change);
    }

    /// The user has gone to this tab.
    pub fn visited(tab: &SavedTab, cx: &mut App) {
        let mut tab = SavedTab { pinned: false, preview: false, ..tab.clone() };
        // Who comes back to a table later does not expect to miss rows.
        if let TabContent::Table { filter, order, .. } = &mut tab.content {
            filter.clear();
            order.clear();
        }
        let recent = &mut cx.default_global::<Self>().recent;
        recent.retain(|other| !other.is_same_as(&tab));
        recent.insert(0, tab);
        recent.truncate(MAX_RECENT);
    }

    fn save(store: &Store, cx: &mut App) {
        let windows = cx.default_global::<Self>();
        let mut saved = SavedTabs { recent: windows.recent.clone(), ..SavedTabs::default() };
        for window in &windows.list {
            match window.is_main {
                true => saved.layout = window.saved.layout.clone(),
                // It would only open to close again.
                false if window.saved.layout.tabs().is_empty() => {}
                false => saved.others.push(window.saved.clone()),
            }
        }
        if !windows.ending && saved != windows.saved {
            // Losing the tabs is not worth a message.
            let _ = store.save_tabs(&saved);
            windows.saved = saved;
        }
    }
}

fn numbers(bounds: Bounds<Pixels>) -> [f32; 4] {
    let Bounds { origin, size } = bounds;
    [origin.x, origin.y, size.width, size.height].map(f32::from)
}

pub fn open_beside(
    bounds: [f32; 4],
    shared: Shared,
    cx: &mut App,
    fill: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>) + 'static,
) {
    let [x, y, width, height] = bounds.map(px);
    let bounds = Bounds { origin: point(x, y), size: size(width, height) };
    // A new one has no place yet, and the display of an old one may be gone.
    let is_visible = cx.displays().iter().any(|display| display.bounds().intersects(&bounds));
    let bounds = if is_visible { bounds } else { Bounds::centered(None, NEW_WINDOW, cx) };
    let opened = gpui_kit::open_window(window_options(bounds), cx, move |window, cx| {
        cx.new(|cx| {
            let mut app = MainWindow::with(shared, false, window, cx);
            fill(&mut app, window, cx);
            app
        })
    });
    // Without a window, the tabs can still be opened again in the main one.
    cx.spawn(async move |_| drop(opened.await)).detach();
}

impl MainWindow {
    /// Does the same in every window.
    pub(super) fn in_all_windows(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        act(self, window, cx);
        let others = Windows::others(self.handle, cx);
        // One of the others may be what has led here.
        cx.defer(move |cx| {
            for other in others {
                update(&other, cx, |app, window, cx| act(app, window, cx));
            }
        });
    }

    /// Whether a question that no tab has asked belongs into this window.
    pub(super) fn is_in_front(&self, cx: &App) -> bool {
        let others = Windows::others(self.handle, cx);
        match cx.active_window().filter(|active| others.iter().any(|(other, _)| other == active)) {
            Some(_) => false,
            None => self.is_main || cx.active_window() == Some(self.handle),
        }
    }

    pub(super) fn save_layout(&self, cx: &mut App) {
        let layout = self.tabs.to_save(cx);
        Windows::change(self.handle, cx, |saved| saved.layout = layout);
        let store = self.workspace.read(cx).store.clone();
        Windows::save(&store, cx);
        Waiting::check(cx);
    }

    pub(super) fn save_bounds(&self, bounds: Bounds<Pixels>, cx: &mut App) {
        Windows::change(self.handle, cx, |saved| saved.bounds = numbers(bounds));
    }

    /// Goes to the other window that shows this, if there is one.
    pub(super) fn open_elsewhere(&self, wanted: &SavedTab, cx: &mut Context<Self>) -> bool {
        let tab = wanted.clone();
        self.leave_to_other(wanted, cx, move |app, window, cx| {
            app.open(tab.clone(), window, cx);
        })
    }

    /// Does something in the other window that shows this, if there is one.
    pub(super) fn leave_to_other(
        &self,
        wanted: &SavedTab,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> bool {
        let Some(other) = Windows::showing(self.handle, wanted, cx) else { return false };
        cx.defer(move |cx| {
            update(&other, cx, |app, window, cx| {
                window.activate_window();
                act(app, window, cx);
            });
        });
        true
    }

    // ------------------------------------------------------------------------
    // Moving tabs
    // ------------------------------------------------------------------------

    /// Takes a tab out of the main window, or brings it back.
    pub(super) fn change_window(&mut self, tab: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let goal = match self.is_main {
            true => Goal::NewWindow([0.; 4]),
            false => match Windows::main(cx) {
                Some(main) => Goal::Window(main),
                None => return,
            },
        };
        self.send_tab(tab, goal, window, cx);
    }

    /// Takes the tab that the user holds to the window below the pointer, or to a new one.
    pub(super) fn on_let_go_outside(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let own = Bounds { origin: Point::default(), size: window.viewport_size() };
        let Some(Held { tab, .. }) = self.held.take().filter(|_| !own.contains(&event.position)) else { return };
        let (from, display) = (window.bounds().origin, window.display(cx).map(|display| display.id()));
        let place = from + event.position;
        let (this, others) = (self.handle, Windows::others(self.handle, cx));
        let app = cx.weak_entity();
        cx.defer(move |cx| {
            let is_below = |(handle, _): &Other, cx: &mut App| {
                let is_below = handle.update(cx, |_, window, cx| {
                    let bounds = window.bounds();
                    // Wayland does not tell where a window is, so all of them seem to be at one place.
                    let is_known = bounds.origin != from;
                    is_known && window.display(cx).map(|display| display.id()) == display && bounds.contains(&place)
                });
                is_below.unwrap_or(false)
            };
            let goal = match others.into_iter().find(|other| is_below(other, cx)) {
                Some(other) => Goal::Window(other),
                // The tab stays below the pointer.
                None => Goal::NewWindow(numbers(Bounds { origin: place - point(px(120.), px(60.)), size: NEW_WINDOW })),
            };
            update(&(this, app), cx, |app, window, cx| {
                let is_alone = !app.is_main && app.tabs.iter().count() == 1;
                if !is_alone || matches!(goal, Goal::Window(_)) {
                    app.send_tab(tab, goal, window, cx);
                }
            });
        });
    }

    fn send_tab(&mut self, tab: EntityId, goal: Goal, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.tabs.tab_mut(tab).map(|tab| tab.view.clone()) else { return };
        // Its edits go along. If they are on their way to the database, it would get them once more.
        if let Tab::Result(tab) = &view
            && tab.read(cx).is_busy()
        {
            return self.note(tr!("{name} is still running.", name = tab.read(cx).title()), cx);
        }
        match view.lost_by_moving(cx) {
            None => self.leave_with(&view, &goal, window, cx),
            Some(message) => {
                let question = Question { title: tr!("Move Tab?"), message, button: tr!("Move") };
                self.confirm(question, window, cx, move |app, window, cx| app.leave_with(&view, &goal, window, cx));
            }
        }
    }

    fn leave_with(&mut self, view: &Tab, goal: &Goal, window: &mut Window, cx: &mut Context<Self>) {
        if let Tab::Result(tab) = view {
            return self.leave_with_rows(tab.clone(), goal.clone(), window, cx);
        }
        // The text of a console goes through its file.
        let console = view.console(cx);
        if let Some(console) = &console
            && let Err(error) = console.update(cx, |console, cx| console.save_console(cx))
        {
            return self.show(Err(error), cx);
        }
        let unsaved = console.as_ref().filter(|console| console.read(cx).is_unsaved_file());
        let text = unsaved.map(|console| console.read(cx).text(cx));
        let Some(saved) = view.saved(cx) else { return };
        self.tabs.take(view.id());
        // Two windows cannot share an editor, so the console leaves as a whole.
        while let Some(other) = self.tabs.find(|tab| console.is_some() && tab.console(cx) == console) {
            self.tabs.take(other);
        }
        self.show_tabs(true, window, cx);
        let other = match goal {
            Goal::Window(other) => other.clone(),
            Goal::NewWindow(bounds) => {
                let layout = SavedLayout::Group(SavedGroup { tabs: vec![saved], active: 0, focused: true });
                return open_beside(*bounds, self.shared(), cx, |app, window, cx| {
                    app.restore_layout(layout, window, cx);
                    app.put_text(text, window, cx);
                });
            }
        };
        cx.defer(move |cx| {
            update(&other, cx, |app, window, cx| {
                window.activate_window();
                app.open(saved.clone(), window, cx);
                app.put_text(text.clone(), window, cx);
            });
        });
    }

    /// Nothing is saved about a result, so the other window gets the rows themselves.
    fn leave_with_rows(&mut self, tab: Entity<ResultTab>, goal: Goal, window: &mut Window, cx: &mut Context<Self>) {
        // The text of an open cell editor comes as an event, which arrives before the deferred part runs.
        let grid = tab.read(cx).result.read(cx).data.read(cx).grid.clone();
        grid.update(cx, |grid, cx| grid.commit(cx));
        cx.defer_in(window, move |app, window, cx| {
            app.tabs.take(tab.entity_id());
            app.show_tabs(true, window, cx);
            let take_in = move |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                let tab = cx.new(|cx| ResultTab::again(&tab, window, cx));
                let tab = Tab::Result(app.follow(tab, window, cx));
                app.add_tab(tab, window, cx);
            };
            match goal {
                Goal::NewWindow(bounds) => open_beside(bounds, app.shared(), cx, take_in),
                Goal::Window(other) => cx.defer(move |cx| {
                    update(&other, cx, |app, window, cx| {
                        window.activate_window();
                        take_in(app, window, cx);
                    });
                }),
            }
        });
    }

    fn put_text(&mut self, text: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((text, tab)) = text.zip(self.active_console(cx)) {
            tab.update(cx, |tab, cx| tab.put_text(text, window, cx));
        }
    }

    // ------------------------------------------------------------------------
    // Closing
    // ------------------------------------------------------------------------

    /// Saves the consoles of all windows that close with this one, and says what would be lost.
    pub(super) fn save_before_closing(&mut self, cx: &mut Context<Self>) -> Vec<String> {
        let mut lost = self.save_own_tabs(cx);
        let others = Windows::others(self.handle, cx).into_iter().filter(|_| self.is_main);
        let windows = others.map(|(handle, _)| handle).chain([self.handle]);
        let tasks: Vec<_> = windows.flat_map(|window| Tasks::of_window(window, cx)).collect();
        lost.extend(tasks.iter().map(|task| tr!("{name} is still running.", name = task.read(cx).title)));
        for (_, app) in Windows::others(self.handle, cx).into_iter().filter(|_| self.is_main) {
            lost.extend(app.update(cx, |app, cx| app.save_own_tabs(cx)).unwrap_or_default());
        }
        lost
    }

    fn save_own_tabs(&mut self, cx: &mut Context<Self>) -> Vec<String> {
        self.save_tabs(cx);
        let failed = self
            .save_consoles(cx)
            .into_iter()
            .map(|e| tr!("A console could not be saved: {error}", error = language::message(&e.message)));
        let tabs: Vec<Tab> = self.tabs.iter().cloned().collect();
        failed.chain(self.lost_by_closing(&tabs, cx)).collect()
    }

    /// The app ends with its main window. Another window leaves its tabs to the main one, where
    /// they can be opened again.
    pub(super) fn about_to_close(&mut self, cx: &mut Context<Self>) {
        if self.is_main {
            cx.default_global::<Windows>().ending = true;
            let others = Windows::others(self.handle, cx);
            cx.defer(move |cx| {
                for (handle, _) in others {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
            });
            return;
        }
        let handle = self.handle;
        for task in Tasks::of_window(handle, cx) {
            LongTask::stop(&task, cx);
        }
        cx.default_global::<Windows>().list.retain(|window| window.handle != handle);
        let closed: Vec<SavedTab> = self.tabs.list_mut().filter_map(|tab: &mut OpenTab| tab.saved(cx)).collect();
        let Some(main) = Windows::main(cx) else { return };
        cx.defer(move |cx| {
            update(&main, cx, |app, _, cx| {
                app.tabs.remember(&closed);
                app.save_layout(cx);
            });
        });
    }

    /// Goes to where the user has started something.
    pub(super) fn go_to_origin(origin: Origin, cx: &mut App) {
        let windows = cx.try_global::<Windows>().into_iter().flat_map(|windows| &windows.list);
        let windows: Vec<Other> = windows.map(|window| (window.handle, window.app.clone())).collect();
        cx.defer(move |cx| {
            for other in windows {
                update(&other, cx, |app, window, cx| {
                    let tab = match origin {
                        Origin::Tab(tab) => {
                            let mut tabs = app.tabs.active().into_iter().chain(app.tabs.iter());
                            tabs.find(|open| open.is_about(tab, cx)).map(Tab::id)
                        }
                        Origin::Dialog(_) | Origin::App => None,
                    };
                    if let Some(tab) = tab {
                        app.activate(tab, window, cx);
                    }
                    if tab.is_some() || origin == Origin::Dialog(app.handle) || (origin == Origin::App && app.is_main) {
                        window.activate_window();
                    }
                });
            }
        });
    }

    /// Goes to a panel, all of which are in the main window, and to a place in the explorer.
    pub(super) fn go_to_panel(&self, panel: Panel, spot: Option<(DataSource, Spot)>, cx: &mut Context<Self>) {
        let Some(main) = Windows::main(cx) else { return };
        cx.defer(move |cx| {
            update(&main, cx, |app, window, cx| {
                window.activate_window();
                app.show_panel(panel, true, window, cx);
                if let Some((source, spot)) = &spot {
                    app.explorer.update(cx, |explorer, cx| explorer.reveal(source, spot, window, cx));
                }
                app.focus_panel(panel, window, cx);
            });
        });
    }
}

/// A window that is gone needs nothing.
fn update(other: &Other, cx: &mut App, act: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>)) {
    let (handle, app) = other;
    let _ = handle.update(cx, |_, window, cx| app.update(cx, |app, cx| act(app, window, cx)));
}
