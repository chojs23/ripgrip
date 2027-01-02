//! Takes over the connections of other tools: those on this computer, and those from a file.

use std::{path::Path, rc::Rc};

use gpui_kit::{
    App, Context, Entity, SharedString, Task, Window,
    component::{Disableable as _, WindowExt as _, button::Button, h_flex, v_flex},
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{
    DataSource, Engine, Result,
    connections::{Connection, Found, Problem, Reason},
};

use crate::{
    backend::Job,
    files::{choose_file, home},
    language::{self, counted, tr},
    theme::{SMALL_TEXT, dp, palette},
    tick_list::{Line, Of, Ticks},
    widgets::{dialog_button, dialog_footer, error_bar, help, plain, small_text, spinner, spoken},
    workspace::Workspace,
};

type OnImport = Rc<dyn Fn(Vec<Connection>, &mut Window, &mut App)>;

pub struct ConnectionsDialog {
    workspace: Entity<Workspace>,
    found: Found,
    ticks: Ticks,
    error: Option<SharedString>,
    reading: Option<Task<()>>,
}

impl ConnectionsDialog {
    /// `on_import` gets what the user picks.
    pub fn open(
        workspace: &Entity<Workspace>,
        on_import: impl Fn(Vec<Connection>, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let on_import: OnImport = Rc::new(on_import);
        let dialog = cx.new(|cx| {
            let mut dialog = Self {
                workspace: workspace.clone(),
                found: Found::default(),
                ticks: Ticks::default(),
                error: None,
                reading: None,
            };
            let workspace = workspace.read(cx);
            let job = workspace.backend.find_connections(home(&workspace.store));
            dialog.read(job, false, cx);
            dialog
        });
        let opened = dialog.clone();
        window.open_dialog(cx, move |window_dialog, _, cx| {
            let (enter, click) = ((dialog.clone(), on_import.clone()), (dialog.clone(), on_import.clone()));
            let has_ticks = !dialog.read(cx).ticks.is_empty();
            plain(window_dialog, dp(860.), cx)
                .title(tr!("Import Connections"))
                .child(dialog.clone())
                .on_ok(move |_, window, cx| Self::import(&enter.0, &enter.1, window, cx))
                .footer(dialog_footer(tr!("Import"), has_ticks, move |window, cx| {
                    if Self::import(&click.0, &click.1, window, cx) {
                        window.close_dialog(cx);
                    }
                }))
        });
        opened
    }

    /// Shows what is in a file, and ticks it, as the user has chosen just this one.
    pub fn read_file(&mut self, path: &Path, cx: &mut Context<Self>) {
        let job = self.workspace.read(cx).backend.read_connections(path.to_owned());
        self.read(job, true, cx);
    }

    fn read(&mut self, job: Job<Result<Found>>, ticks: bool, cx: &mut Context<Self>) {
        self.error = None;
        self.reading = Some(cx.spawn(async move |dialog, cx| {
            let Ok(found) = job.await else { return };
            let _ = dialog.update(cx, |dialog, cx| {
                dialog.reading = None;
                match found {
                    Ok(found) => dialog.take(found, ticks, cx),
                    Err(error) => dialog.error = Some(language::message(&error.message).into_owned().into()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn take(&mut self, found: Found, ticks: bool, cx: &App) {
        for connection in found.connections {
            let all = &mut self.found.connections;
            let known = all.iter().position(|other| {
                is_same(&other.source, &connection.source) && other.source.name == connection.source.name
            });
            let index = known.unwrap_or(all.len());
            let is_here = self.workspace.read(cx).sources().iter().any(|other| is_same(other, &connection.source));
            if known.is_none() {
                all.push(connection);
            }
            if ticks && !is_here {
                self.ticks.add(index);
            }
        }
        for problem in found.problems {
            if !self.found.problems.contains(&problem) {
                self.found.problems.push(problem);
            }
        }
    }

    /// Whether a click closes the dialog, as there is something to import.
    fn import(dialog: &Entity<Self>, on_import: &OnImport, window: &mut Window, cx: &mut App) -> bool {
        let state = dialog.read(cx);
        let connections: Vec<_> = state.ticks.of(&state.found.connections).cloned().collect();
        if connections.is_empty() {
            return false;
        }
        on_import(connections, window, cx);
        true
    }

    fn lines(&self, cx: &App) -> Vec<Line> {
        let here = self.workspace.read(cx).sources();
        let line = |connection: &Connection| {
            let source = &connection.source;
            Line {
                name: source.name.clone(),
                is_known: here.iter().any(|other| is_same(other, source)),
                about: vec![(126., connection.origin.clone()), (120., source.engine.label().to_owned())],
                place: match (source.engine, source.database.as_str()) {
                    (Engine::Sqlite | Engine::DuckDb, file) => file.to_owned(),
                    (Engine::DynamoDb, _) => source.host.clone(),
                    (_, "") => source.address(),
                    (_, database) => format!("{}/{database}", source.address()),
                },
            }
        };
        self.found.connections.iter().map(line).collect()
    }
}

/// Whether both lead to the same data.
fn is_same(one: &DataSource, other: &DataSource) -> bool {
    // The same address behind another SSH server is another database.
    let gate = |source: &DataSource| {
        let (server, port) = source.ssh.as_ref()?.address();
        Some((server.rsplit('@').next()?.to_lowercase(), port.unwrap_or("22").to_owned()))
    };
    let place = |source: &DataSource| (source.engine, source.host.to_lowercase(), source.port, gate(source));
    place(one) == place(other) && one.database == other.database && one.user == other.user
}

fn describe(problem: &Problem) -> String {
    let reason = match &problem.reason {
        Reason::Unknown(database) => tr!("{database} is not supported", database),
        Reason::NoPort => tr!("The port is not published").to_owned(),
        Reason::NoHost => tr!("The host is missing").to_owned(),
        Reason::JumpServer => tr!("Imported without the jump server").to_owned(),
        Reason::Broken(message) => language::message(message).into_owned(),
    };
    format!("{}: {reason}", problem.name)
}

impl Render for ConnectionsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let dialog = cx.entity();
        // Another file would end the reading.
        let choose = Button::new("choose-file").label(tr!("Choose a File…")).disabled(self.reading.is_some());
        let choose = dialog_button(choose, move |window, cx| {
            dialog.update(cx, |_, cx| {
                choose_file(window, cx, |dialog: &mut Self, path, _, cx| dialog.read_file(&path, cx));
            });
        });
        let files = help(
            tr!(
                "data-sources.json of DBeaver, Connections.plist of TablePlus, or a Docker Compose file. Passwords of TablePlus stay in its keychain."
            ),
            cx,
        );
        let lines = self.lines(cx);
        let ticks: Of<Self> = |dialog| &mut dialog.ticks;
        let label = tr!("{connections} found", connections = counted(lines.len(), "connection"));
        let problems = self.found.problems.iter();
        let problems =
            problems.map(|problem| spoken(describe(problem)).text_size(SMALL_TEXT).text_color(colors.warning));
        let problems: Vec<_> = problems.collect();
        v_flex()
            .gap(dp(12.))
            .child(h_flex().gap(dp(8.)).child(choose).child(files))
            .children(self.error.clone().map(|error| error_bar(error, cx)))
            .map(|body| match lines.is_empty() {
                _ if self.reading.is_some() => body.child(spinner(cx)),
                true => body.child(small_text(tr!("No connections found"), colors.text_muted)),
                false => body.child(self.ticks.all(label, &lines, ticks, cx)).child(self.ticks.list(lines, ticks, cx)),
            })
            .when(!problems.is_empty(), |body| {
                body.child(v_flex().id("problems").max_h(dp(120.)).overflow_y_scroll().gap(dp(4.)).children(problems))
            })
    }
}
