//! Lets the user decide what AI tools may do, and connects them.

use std::{io::ErrorKind, path::PathBuf};

use gpui_kit::{
    App, ClipboardItem, Context, Entity, Global, SharedString, Subscription, Task, Window,
    assets::IconName,
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        menu::PopupMenuItem,
        v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{Affected, DataSource, McpAccess};
use ripgrip_mcp::clients::{Client, Way};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::{
    approval_dialog::ask_for_approval,
    backend::{Backend, ToolEvent, can_be_lent},
    language::{self, tr},
    logos::logo,
    settings::{self, settings},
    theme::{TEXT, dp, palette, source_color},
    widgets::{
        Question, ask, choice_from, dialog_button, icon_button, icon_label, opens_menu, plain, small_text, spoken,
        with_help,
    },
    workspace::Workspace,
};

/// The server that AI tools ask.
pub struct McpServer {
    state: State,
    /// What the state is about.
    applied: McpAccess,
    /// Where the server puts what it needs the user for.
    events: mpsc::UnboundedSender<ToolEvent>,
    /// Waits for the server. A newer one replaces it.
    _starting: Option<Task<()>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Off,
    Starting,
    On(u16),
    Failed(String),
}

impl Global for McpServer {}

impl McpServer {
    /// Follows the settings from now on.
    pub fn follow(workspace: &Entity<Workspace>, cx: &mut App) {
        let (events, mut inbox) = mpsc::unbounded_channel();
        cx.set_global(Self { state: State::Off, applied: McpAccess::default(), events, _starting: None });
        let workspace = workspace.clone();
        let answering = workspace.clone();
        cx.spawn(async move |cx| {
            while let Some(event) = inbox.recv().await {
                cx.update(|cx| Self::answer(event, &answering, cx));
            }
        })
        .detach();
        Self::apply(&workspace, false, cx);
        settings::on_change(cx, move |cx| Self::apply(&workspace, false, cx));
    }

    pub fn state(cx: &App) -> State {
        cx.try_global::<Self>().map(|tools| tools.state.clone()).unwrap_or_default()
    }

    fn answer(event: ToolEvent, workspace: &Entity<Workspace>, cx: &mut App) {
        match event {
            ToolEvent::Approve(wish, answer) => ask_for_approval(wish, answer, workspace, cx),
            ToolEvent::HasRun(wish) => {
                let (id, engine) = (wish.source.id, wish.source.engine);
                // Nobody looks at a structure that is not loaded.
                let Some(catalog) = workspace.read(cx).catalog(id) else { return };
                let changed = Affected::by(&wish.sql, engine, Some(catalog), None);
                workspace.update(cx, |workspace, cx| workspace.follow_change(id, changed, cx));
            }
        }
    }

    /// `anew` also restarts a server with the same settings, for a new key.
    fn apply(workspace: &Entity<Workspace>, anew: bool, cx: &mut App) {
        let mcp = settings(cx).mcp.clone();
        if cx.global::<Self>().applied == mcp && !anew {
            return;
        }
        let (backend, store) = (workspace.read(cx).backend.clone(), workspace.read(cx).store.clone());
        let key = if mcp.is_on { store.mcp_key() } else { Ok(String::new()) };
        let (state, key) = match key {
            Ok(key) => (if mcp.is_on { State::Starting } else { State::Off }, key),
            // Nobody can get in without a key, but what runs has to end.
            Err(error) => (State::Failed(language::message(&error.message).into_owned()), String::new()),
        };
        let wanted = McpAccess { is_on: state == State::Starting, ..mcp.clone() };
        let waits = wanted.is_on.then(|| Self::wait(&backend, wanted.clone(), key.clone(), workspace.clone(), cx));
        if waits.is_none() {
            drop(backend.lend(wanted, key, cx.global::<Self>().events.clone()));
        }
        let server = cx.global_mut::<Self>();
        (server.state, server.applied, server._starting) = (state, mcp, waits);
    }

    fn wait(backend: &Backend, mcp: McpAccess, key: String, workspace: Entity<Workspace>, cx: &mut App) -> Task<()> {
        let started = backend.lend(mcp.clone(), key, cx.global::<Self>().events.clone());
        cx.spawn(async move |cx| {
            let Ok(started) = started.await else { return };
            let state = match started {
                Ok(Some(port)) => State::On(port),
                Ok(None) => return,
                Err(error) if error.kind() == ErrorKind::AddrInUse => State::Failed(match mcp.port {
                    Some(port) => tr!("Port {port} is already in use", port),
                    None => tr!("No port is free for the MCP server").into(),
                }),
                Err(error) => State::Failed(error.to_string()),
            };
            cx.update(|cx| {
                // The tools look for the app at the same place the next time.
                if let State::On(port) = state
                    && mcp.port != Some(port)
                {
                    cx.global_mut::<Self>().applied.port = Some(port);
                    let _ = settings::change(&workspace, cx, |settings| settings.mcp.port = Some(port));
                }
                cx.global_mut::<Self>().state = state;
            });
        })
    }
}

pub struct McpDialog {
    workspace: Entity<Workspace>,
    error: Option<String>,
    /// Those that are on this computer, and whether they know the way to the server.
    clients: Vec<(Client, bool)>,
    /// Says what a click has done, at the client that it was for.
    note: Option<(Option<Client>, &'static str)>,
    _looking: Task<()>,
    _changes: [Subscription; 3],
}

impl McpDialog {
    pub fn open(workspace: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
        let dialog = cx.new(|cx| {
            let mut dialog = Self {
                workspace: workspace.clone(),
                error: None,
                clients: Vec::new(),
                note: None,
                _looking: Task::ready(()),
                _changes: [
                    cx.observe_global::<McpServer>(Self::look),
                    settings::observe(cx, Self::look),
                    cx.observe(workspace, |_, _, cx| cx.notify()),
                ],
            };
            dialog.look(cx);
            dialog
        });
        window.open_dialog(cx, move |window_dialog, _, cx| {
            let close = Button::new("close").label(tr!("Close")).primary();
            let close = dialog_button(close, |window, cx| window.close_dialog(cx));
            plain(window_dialog, dp(620.), cx)
                .title(tr!("MCP Server"))
                .child(dialog.clone())
                .footer(h_flex().justify_end().child(close))
        });
    }

    fn change(&mut self, change: impl FnOnce(&mut McpAccess), cx: &mut Context<Self>) {
        let saved = settings::change(&self.workspace, cx, |settings| change(&mut settings.mcp));
        self.error = saved
            .err()
            .map(|error| tr!("The settings could not be saved: {error}", error = language::message(&error.message)));
        self.note = None;
        cx.notify();
    }

    /// Where the clients have their settings.
    fn home(&self, cx: &App) -> PathBuf {
        // Those of the developer are none of the business of a test.
        if cfg!(test) {
            return self.workspace.read(cx).store.root().join("home");
        }
        std::env::home_dir().unwrap_or_default()
    }

    /// `None` as long as the server has never been on.
    fn way(&self, cx: &App) -> Option<ripgrip_db::Result<Way>> {
        let address = ripgrip_mcp::address(settings(cx).mcp.port?);
        Some(self.workspace.read(cx).store.mcp_key().map(|key| Way { address, key }))
    }

    /// Finds the clients again. Their files can be large.
    fn look(&mut self, cx: &mut Context<Self>) {
        let (home, way) = (self.home(cx), self.way(cx).and_then(Result::ok));
        let looking = cx.background_executor().spawn(async move {
            let installed = Client::ALL.into_iter().filter(|client| client.is_installed(&home));
            let knows = |client: Client| way.as_ref().is_some_and(|way| client.is_configured(&home, way));
            installed.map(|client| (client, knows(client))).collect()
        });
        self._looking = cx.spawn(async move |dialog, cx| {
            let clients = looking.await;
            let _ = dialog.update(cx, |dialog, cx| {
                dialog.clients = clients;
                cx.notify();
            });
        });
        cx.notify();
    }

    fn configure(&mut self, client: Client, cx: &mut Context<Self>) {
        let done = match self.way(cx) {
            Some(Ok(way)) => client.configure(&self.home(cx), &way).map_err(|error| error.to_string()),
            Some(Err(error)) => Err(error.message),
            None => return,
        };
        self.error = done.err().map(|error| {
            let error = language::message(&error).into_owned();
            tr!("The settings of {client} could not be changed: {error}", client = client.label(), error)
        });
        self.note = self.error.is_none().then_some((Some(client), tr!("Restart it to connect")));
        self.look(cx);
    }

    fn lend(&mut self, id: Uuid, is_lent: bool, cx: &mut Context<Self>) {
        // Those that are gone are dropped, so that they stay unknown if they come back from a file.
        let known: Vec<_> = self.workspace.read(cx).sources().iter().map(|source| source.id).collect();
        self.change(
            |mcp| {
                mcp.sources.retain(|id| known.contains(id));
                if is_lent {
                    mcp.sources.insert(id)
                } else {
                    mcp.sources.remove(&id)
                };
                // Whoever lends it again later starts with the safe choice.
                mcp.writes = mcp.writes.intersection(&mcp.sources).copied().collect();
            },
            cx,
        );
    }

    /// Puts the settings on the clipboard, and not into the history of the app: they have the key in them.
    /// Most tools read the form of Claude Code.
    fn copy(&mut self, client: Option<Client>, cx: &mut Context<Self>) {
        match self.way(cx) {
            Some(Ok(way)) => {
                cx.write_to_clipboard(ClipboardItem::new_string(client.unwrap_or(Client::ClaudeCode).config(&way)));
                self.note = Some((client, tr!("Copied")));
            }
            Some(Err(error)) => self.error = Some(language::message(&error.message).into_owned()),
            None => {}
        }
        cx.notify();
    }

    fn ask_for_new_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: tr!("Make New Key"),
            message: tr!("Connected tools lose access.").into(),
            button: tr!("Make New Key"),
        };
        let dialog = cx.entity();
        ask(question, window, cx, move |window, cx| {
            window.close_dialog(cx);
            dialog.update(cx, |dialog, cx| {
                let renewed = dialog.workspace.read(cx).store.renew_mcp_key();
                dialog.error = renewed.err().map(|error| language::message(&error.message).into_owned());
                dialog.note = None;
                McpServer::apply(&dialog.workspace, true, cx);
                dialog.look(cx);
            });
        });
    }

    fn source(&self, source: &DataSource, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (colors, id, mcp) = (palette(cx), source.id, &settings(cx).mcp);
        let (is_lent, may_write) = (mcp.sources.contains(&id), mcp.writes.contains(&id));
        let (icon, color) = logo(source.engine, self.workspace.read(cx).is_mariadb(id), cx.theme().is_dark());
        let check = Checkbox::new(SharedString::from(id.to_string()))
            .label(source.name.clone())
            .checked(is_lent)
            .on_change(cx.listener(move |dialog, on: &bool, _, cx| dialog.lend(id, *on, cx)));
        let mark = source.color.map(|color| div().size(dp(8.)).rounded_full().bg(source_color(color)));
        let dialog = cx.weak_entity();
        let access = is_lent.then(|| match source.read_only {
            true => small_text(tr!("Read-only"), colors.text_muted).into_any_element(),
            false => {
                let button = Button::new(SharedString::from(format!("access-{id}"))).ghost().small();
                let button = button.accessibility_label(tr!("Access to {source}", source = source.name));
                let label = |may_write| if may_write { tr!("Read and write") } else { tr!("Read-only") };
                choice_from(
                    button,
                    [false, true],
                    may_write,
                    move |on| label(on).into(),
                    move |on, _, cx| {
                        let change = |mcp: &mut McpAccess| {
                            match on {
                                true => mcp.writes.insert(id),
                                false => mcp.writes.remove(&id),
                            };
                        };
                        let _ = dialog.update(cx, |dialog, cx| dialog.change(change, cx));
                    },
                )
                .into_any_element()
            }
        });
        h_flex()
            .h(dp(28.))
            .flex_none()
            .gap(dp(8.))
            .child(check)
            .child(icon.size(dp(14.)).text_color(color))
            .children(mark)
            .child(small_text(source.folder.clone(), colors.text_faint).truncate())
            .child(div().flex_1())
            .children(access)
    }

    /// `None` stands for all that this app does not know.
    fn client(&self, client: Option<Client>, is_configured: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (colors, can_connect) = (palette(cx), settings(cx).mcp.port.is_some());
        let name = client.map_or(tr!("Other clients"), Client::label);
        let id = |part: &str| SharedString::from(format!("{part}-{name}"));
        let note = self.note.filter(|(at, _)| *at == client).map(|(_, note)| note);
        let note = note.or(is_configured.then(|| tr!("Configured"))).map(|note| small_text(note, colors.text_muted));
        // The menu of a client is told from the others by the row that it is in.
        let row = h_flex().id(name).h(dp(32.)).gap(dp(8.)).child(div().flex_1().child(name)).children(note);
        let Some(client) = client else {
            let copy = Button::new(id("copy")).label(tr!("Copy Config")).disabled(!can_connect);
            return row.child(copy.on_click(cx.listener(|dialog, _, _, cx| dialog.copy(None, cx))));
        };
        let configure = (!is_configured).then(|| {
            Button::new(id("configure"))
                .label(tr!("Auto-Configure"))
                .accessibility_label(tr!("Auto-Configure {client}", client = name))
                .disabled(!can_connect)
                .on_click(cx.listener(move |dialog, _, _, cx| dialog.configure(client, cx)))
        });
        let (dialog, file) = (cx.weak_entity(), client.file(&self.home(cx)));
        let more = icon_button(IconName::EllipsisVertical, tr!("More"), true, cx)
            .accessibility_label(tr!("More for {client}", client = name));
        let menu = opens_menu(more, move |menu, _, _| {
            let (dialog, file) = (dialog.clone(), file.clone());
            let copy = PopupMenuItem::new(tr!("Copy Config")).disabled(!can_connect);
            let open = PopupMenuItem::new(tr!("Open Client Settings File")).disabled(!file.exists());
            menu.item(copy.on_click(move |_, _, cx| {
                let _ = dialog.update(cx, |dialog, cx| dialog.copy(Some(client), cx));
            }))
            .item(open.on_click(move |_, _, cx| cx.open_with_system(&file)))
        });
        row.children(configure).child(menu)
    }
}

impl Render for McpDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (colors, state) = (palette(cx), McpServer::state(cx));
        let port = if let State::On(port) = state { Some(port) } else { None };
        let switch = Checkbox::new("mcp-server")
            .label(tr!("Enable MCP server"))
            .checked(settings(cx).mcp.is_on)
            .on_change(cx.listener(|dialog, on: &bool, _, cx| dialog.change(|mcp| mcp.is_on = *on, cx)));
        let address = port.map(|port| small_text(ripgrip_mcp::address(port), colors.text_muted));

        let error = match (&self.error, &state) {
            (Some(error), _) | (None, State::Failed(error)) => Some(error.clone()),
            _ => None,
        };
        // Otherwise the next start would fail as well.
        let is_blocked = matches!(state, State::Failed(_)) && settings(cx).mcp.port.is_some();
        let other_port = is_blocked.then(|| {
            let choose = cx.listener(|dialog, _, _, cx| dialog.change(|mcp| mcp.port = None, cx));
            Button::new("other-port").label(tr!("Use Another Port")).on_click(choose)
        });
        let error = error.map(|error| {
            let error = div().flex_1().child(icon_label(IconName::CircleAlert, error, colors.danger));
            h_flex().gap(dp(8.)).child(error).children(other_port)
        });

        let sources = self.workspace.read(cx).sources().iter().filter(|source| can_be_lent(source));
        let sources: Vec<_> = sources.cloned().collect();
        let rows: Vec<_> = sources.iter().map(|source| self.source(source, cx).into_any_element()).collect();
        let list = v_flex()
            .id("sources")
            .max_h(dp(260.))
            .p(dp(8.))
            .border_1()
            .border_color(colors.border)
            .rounded(dp(6.))
            .overflow_y_scroll()
            .children(rows);

        let clients = self.clients.clone().into_iter().map(|(client, is_configured)| (Some(client), is_configured));
        let clients = clients.chain([(None, false)]);
        let clients: Vec<_> = clients.map(|(client, is)| self.client(client, is, cx).into_any_element()).collect();
        let new_key = Button::new("new-key").label(tr!("Make New Key…")).disabled(port.is_none());
        let new_key = new_key.on_click(cx.listener(|dialog, _, window, cx| dialog.ask_for_new_key(window, cx)));
        v_flex()
            .text_size(TEXT)
            .gap(dp(12.))
            .child(h_flex().justify_between().child(switch).children(address))
            .children(error)
            .when(!sources.is_empty(), |form| {
                let title = spoken(tr!("Data sources"));
                let title = with_help(title, tr!("Query results are sent to the AI service"), cx);
                form.child(v_flex().gap(dp(6.)).child(title).child(list))
            })
            .child(v_flex().child(spoken(tr!("Clients"))).children(clients))
            .child(h_flex().child(new_key))
    }
}
