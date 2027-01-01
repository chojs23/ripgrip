//! The line at the bottom of the window: where the tab in front is, what has happened last, and
//! where the caret is.

use gpui_kit::{
    Anchor, App, Context, Div, Entity, Focusable as _, Role, SharedString,
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::PopupMenuItem,
        popover::Popover,
        v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{Charset, Engine, LineBreak, Panel, SavedTab, Side, TabContent, TextFormat, diagram::Scope};

use crate::{
    app::{MainWindow, OpenMcpServer, STATUS_BAR_HEIGHT, commands::RecordMacro, macros},
    console_session::ConsoleSession,
    editor::ToggleColumns,
    explorer::Spot,
    language::{counted, tr},
    line_dialog::GoToLine,
    mcp_server::{McpServer, State},
    tasks::{LongTask, Tasks, duration},
    theme::{SMALL_TEXT, TEXT, dp, palette},
    updates::Updates,
    widgets::{icon_button, opens_menu, small_text, spinner, text_button},
};

impl MainWindow {
    pub(super) fn status_bar(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let color = if self.status.is_error { colors.danger } else { colors.text_muted };
        // Some errors have several lines.
        let text = small_text(self.status.text.replace('\n', " "), color)
            .flex_1()
            .min_w_0()
            .truncate()
            // The rest of a long message is there, and so are the older ones.
            .on_click(cx.listener(|app, _, _, cx| app.go_to_panel(Panel::Notifications, None, cx)));
        let connection = self.tabs.active().map(|tab| tab.source(cx)).map(|source| {
            let place = match source.engine.is_file() {
                _ if source.joins => String::new(),
                _ if source.is_written() => source.files_text().replace('\n', ", "),
                true => source.database.clone(),
                false if source.engine == Engine::DynamoDb => source.aws_place(),
                false if source.user.is_empty() => source.address(),
                false => format!("{}@{}", source.user, source.address()),
            };
            small_text(place, colors.text_muted).max_w(dp(320.)).min_w_0().truncate()
        });
        // All the room is for the tab otherwise, and only the main window has panels.
        let panels = (self.is_main && self.focused.is_none()).then(|| self.panel_buttons(Side::Bottom, cx).flex_none());
        h_flex()
            .h(STATUS_BAR_HEIGHT)
            .flex_none()
            .pl(dp(8.))
            .pr(dp(14.))
            .gap(dp(16.))
            .children(panels)
            .child(text)
            .children(tasks(cx))
            .children(update(cx))
            .children(open_transactions(cx))
            .children(mcp_server(cx))
            .children(macro_recording(cx))
            .children(self.vim_mode(cx))
            .children(self.column_mode(cx))
            .children(self.caret_place(cx))
            .children(self.text_format(cx))
            .children(connection)
    }

    /// The way through the explorer to what the tab shows. Each part leads there.
    pub(super) fn path(&self, cx: &mut Context<Self>) -> Option<Div> {
        let colors = palette(cx);
        let tab = self.tabs.active()?;
        let source = tab.source(cx).clone();
        let [name, ..] = tab.names(cx);
        let schema = tab.saved(cx).as_ref().and_then(schema_of);
        // One of several databases of a server has a source of its own.
        let server = self.workspace.read(cx).source(source.root()).filter(|_| source.parent.is_some());
        let mut parts =
            Vec::from_iter(server.map(|server| (server.name.clone(), Some((server.clone(), Spot::Source)))));
        let database = if parts.is_empty() { &source.name } else { &source.database };
        parts.push((database.clone(), Some((source.clone(), Spot::Source))));
        parts.extend(schema.map(|schema| (schema.clone(), Some((source, Spot::Schema(schema))))));
        parts.push((name, None));
        let parts = parts.into_iter().enumerate().map(|(index, (text, spot))| {
            let text = SharedString::from(text);
            let part = div()
                .id(("path", index))
                .role(Role::Link)
                .aria_label(text.clone())
                .test_support()
                .max_w(dp(220.))
                .truncate()
                .hover(|style| style.text_color(colors.text))
                .on_click(cx.listener(move |app, _, _, cx| match &spot {
                    Some(spot) => app.go_to_panel(Panel::Explorer, Some(spot.clone()), cx),
                    None => {
                        if let Some(tab) = app.tabs.active() {
                            app.select_in_explorer(tab, false, cx);
                        }
                    }
                }))
                .child(text);
            let arrow = Icon::new(IconName::ChevronRight).size(dp(12.)).text_color(colors.text_faint);
            h_flex().gap(dp(2.)).when(index > 0, |parts| parts.child(arrow)).child(part)
        });
        let parts: Vec<_> = parts.collect();
        Some(h_flex().gap(dp(2.)).flex_none().text_size(SMALL_TEXT).text_color(colors.text_muted).children(parts))
    }

    fn vim_mode(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let mode = self.tabs.active()?.editor(cx)?.read(cx).vim_mode()?;
        Some(small_text(mode, palette(cx).text_muted).flex_none())
    }

    /// Tells why the arrows select a block, and leads out of that.
    fn column_mode(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let editor = self.tabs.active()?.editor(cx).filter(|editor| editor.read(cx).selects_columns())?;
        let label = text_button("columns", tr!("Column Selection"), palette(cx).text_muted);
        Some(label.text_size(SMALL_TEXT).flex_none().on_click(move |_, window, cx: &mut App| {
            editor.focus_handle(cx).focus(window, cx);
            window.dispatch_action(Box::new(ToggleColumns), cx);
        }))
    }

    /// The line and the column of the caret, and how much is selected.
    fn caret_place(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let editor = self.tabs.active()?.editor(cx)?;
        let place = text_button("caret", editor.read(cx).place(cx), palette(cx).text_muted);
        Some(place.text_size(SMALL_TEXT).flex_none().on_click(move |_, window, cx: &mut App| {
            editor.focus_handle(cx).focus(window, cx);
            window.dispatch_action(Box::new(GoToLine), cx);
        }))
    }

    /// The line breaks and the encoding of a file, with other ones to choose from.
    fn text_format(&self, cx: &mut Context<Self>) -> Option<Div> {
        let tab = self.active_console(cx)?;
        let format = tab.read(cx).format()?;
        let is_unsaved = tab.read(cx).is_unsaved_file();
        let button = |name: &'static str, text: String| {
            let label = div().text_size(SMALL_TEXT).text_color(palette(cx).text_muted).child(text.clone());
            Button::new(name).ghost().xsmall().accessibility_label(format!("{name}: {text}")).child(label)
        };
        let save = {
            let tab = tab.downgrade();
            move |label: String, wanted: TextFormat| {
                let tab = tab.clone();
                PopupMenuItem::new(label).checked(wanted == format).on_click(move |_, window, cx| {
                    let _ = tab.update(cx, |tab, cx| tab.save_with(wanted, window, cx));
                })
            }
        };
        let save_line_break = save.clone();
        let line_break =
            opens_menu(button(tr!("Line Breaks"), format.line_break.label().to_owned()), move |menu, _, _| {
                LineBreak::ALL.into_iter().fold(menu, |menu, line_break| {
                    menu.item(save_line_break(line_break.label().to_owned(), TextFormat { line_break, ..format }))
                })
            });
        let tab = tab.downgrade();
        let charset = opens_menu(button(tr!("Encoding"), format.charset.label()), move |menu, _, _| {
            // Reading the file again would drop what is not saved.
            let menu = Charset::ALL.into_iter().fold(menu.label(tr!("Read Again As")), |menu, charset| {
                let tab = tab.clone();
                let read = PopupMenuItem::new(charset.label()).disabled(is_unsaved);
                menu.item(read.on_click(move |_, window, cx| {
                    let _ = tab.update(cx, |tab, cx| tab.read_as(charset, window, cx));
                }))
            });
            Charset::ALL.into_iter().fold(menu.separator().label(tr!("Convert To")), |menu, charset| {
                menu.item(save(charset.label(), TextFormat { charset, ..format }))
            })
        });
        Some(h_flex().flex_none().child(line_break).child(charset))
    }
}

/// Somebody else can read data sources now, and the user should not forget that.
fn mcp_server(cx: &mut Context<MainWindow>) -> Option<impl IntoElement + use<>> {
    let colors = palette(cx);
    let (text, color) = match McpServer::state(cx) {
        State::Off | State::Starting => return None,
        State::On(_) => (tr!("MCP Server On"), colors.text_muted),
        State::Failed(_) => (tr!("MCP Server Failed"), colors.danger),
    };
    let label = text_button("mcp-server", text, color).text_size(SMALL_TEXT).flex_none();
    Some(label.on_click(|_, window, cx: &mut App| window.dispatch_action(Box::new(OpenMcpServer), cx)))
}

/// A newer version of the app. The user decides when it is a good time for it.
fn update(cx: &App) -> Option<impl IntoElement + use<>> {
    let (text, action) = Updates::notice(cx)?;
    let label = text_button("update", text, palette(cx).link).text_size(SMALL_TEXT).flex_none();
    Some(label.on_click(move |_, window, cx: &mut App| window.dispatch_action(action.boxed_clone(), cx)))
}

/// Tells that the keys are recorded, and ends that.
fn macro_recording(cx: &App) -> Option<impl IntoElement + use<>> {
    macros::is_recording(cx).then(|| {
        let label = text_button("macro", tr!("Recording Macro"), palette(cx).danger);
        label.text_size(SMALL_TEXT).flex_none().on_click(|_, window, cx: &mut App| {
            window.dispatch_action(Box::new(RecordMacro), cx);
        })
    })
}

/// They keep their locks, wherever the user is now.
fn open_transactions(cx: &mut Context<MainWindow>) -> Option<impl IntoElement + use<>> {
    let text = match ConsoleSession::forgotten(cx).as_slice() {
        [] => return None,
        [session] => session.read(cx).transaction_title(cx),
        several => counted(several.len(), "open transaction"),
    };
    let label = text_button("open-transactions", text, palette(cx).warning).text_size(SMALL_TEXT);
    let show = cx.listener(|app, _, _, cx| app.go_to_panel(Panel::Notifications, None, cx));
    Some(label.max_w(dp(300.)).truncate().on_click(show))
}

/// What runs for a while already. A click lists it, with a way to stop each.
fn tasks(cx: &mut Context<MainWindow>) -> Option<Popover> {
    let running = Tasks::shown(cx);
    let text = match running.as_slice() {
        [] => return None,
        [task] => match task.read(cx) {
            LongTask { title, progress: Some(progress), .. } => format!("{title}: {progress}"),
            LongTask { title, .. } => title.to_string(),
        },
        several => tr!("{tasks} running", tasks = counted(several.len(), "task")),
    };
    let text = SharedString::from(text);
    let label = div().max_w(dp(300.)).truncate().text_size(SMALL_TEXT).child(text.clone());
    let button = Button::new("tasks").ghost().xsmall().accessibility_label(text);
    let button = button.child(h_flex().gap(dp(6.)).child(spinner(cx)).child(label));
    Some(Popover::new("running").anchor(Anchor::BottomRight).trigger(button).content(|_, _, cx| {
        v_flex().w(dp(380.)).gap(dp(6.)).text_size(TEXT).children(
            Tasks::shown(cx).into_iter().enumerate().map(|(index, task)| task_row(index, task, cx)).collect::<Vec<_>>(),
        )
    }))
}

fn task_row(index: usize, task: Entity<LongTask>, cx: &App) -> Div {
    let LongTask { title, progress, started, is_stopping, origin, .. } = task.read(cx);
    let (origin, colors) = (*origin, palette(cx));
    let time = duration(started.elapsed());
    let details = match progress {
        _ if *is_stopping => tr!("Stopping…").to_owned(),
        Some(progress) => format!("{progress} · {time}"),
        None => time,
    };
    let name = div()
        .id(("task", index))
        .role(Role::Link)
        .aria_label(title.clone())
        .test_support()
        .truncate()
        .hover(|style| style.text_color(colors.accent))
        .on_click(move |_, _, cx| MainWindow::go_to_origin(origin, cx))
        .child(title.clone());
    let stop = icon_button(IconName::CircleStop, tr!("Stop"), !is_stopping, cx)
        .on_click(move |_, _, cx| LongTask::stop(&task, cx));
    let texts = v_flex().flex_1().min_w_0().child(name).child(small_text(details, colors.text_muted));
    // Each row has the same button.
    h_flex().gap(dp(8.)).child(texts).child(div().id(("stop", index)).child(stop))
}

fn schema_of(tab: &SavedTab) -> Option<String> {
    let schema = match &tab.content {
        TabContent::Table { schema, .. } | TabContent::VirtualView { schema, .. } => schema,
        TabContent::Ddl(object) => &object.schema,
        TabContent::Diagram(Scope::Table { schema, .. }) => schema,
        _ => return None,
    };
    Some(schema.clone())
}
