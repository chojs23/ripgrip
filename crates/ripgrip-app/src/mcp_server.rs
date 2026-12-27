//! Lets the user decide what AI tools may read, and shows how to connect one.

use std::io::ErrorKind;

use gpui_kit::{
    App, ClipboardItem, Context, Entity, Global, SharedString, Subscription, Task, Window,
    assets::IconName,
    component::{
        ActiveTheme as _, Disableable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex, v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{DataSource, McpAccess};
use serde_json::json;
use uuid::Uuid;

use crate::{
    backend::{Backend, can_be_lent},
    language::{self, tr},
    logos::logo,
    settings::{self, settings},
    theme::{TEXT, dp, palette, source_color},
    widgets::{Question, ask, dialog_button, icon_label, plain, small_text, spoken},
    workspace::Workspace,
};

/// The server that AI tools ask.
#[derive(Default)]
pub struct McpServer {
    state: State,
    /// What the state is about.
    applied: McpAccess,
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
        cx.set_global(Self::default());
        let workspace = workspace.clone();
        Self::apply(&workspace, false, cx);
        settings::on_change(cx, move |cx| Self::apply(&workspace, false, cx));
    }

    pub fn state(cx: &App) -> State {
        cx.try_global::<Self>().map(|tools| tools.state.clone()).unwrap_or_default()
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
            drop(backend.lend(wanted, key));
        }
        cx.set_global(Self { state, applied: mcp, _starting: waits });
    }

    fn wait(backend: &Backend, mcp: McpAccess, key: String, workspace: Entity<Workspace>, cx: &mut App) -> Task<()> {
        let started = backend.lend(mcp.clone(), key);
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
    has_copied: bool,
    _changes: [Subscription; 3],
}

impl McpDialog {
    pub fn open(workspace: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
        let dialog = cx.new(|cx| Self {
            workspace: workspace.clone(),
            error: None,
            has_copied: false,
            _changes: [
                cx.observe_global::<McpServer>(|_, cx| cx.notify()),
                settings::observe(cx, |_, cx| cx.notify()),
                cx.observe(workspace, |_, _, cx| cx.notify()),
            ],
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
        self.has_copied = false;
        cx.notify();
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
            },
            cx,
        );
    }

    /// Puts it on the clipboard, and not into the history of the app: it has the key in it.
    fn copy(&mut self, text: fn(&str, &str) -> String, port: u16, cx: &mut Context<Self>) {
        match self.workspace.read(cx).store.mcp_key() {
            Ok(key) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text(&ripgrip_mcp::address(port), &key)));
                self.has_copied = true;
            }
            Err(error) => self.error = Some(language::message(&error.message).into_owned()),
        }
        cx.notify();
    }

    fn ask_for_new_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: tr!("Make New Key"),
            message: tr!("Connected tools lose access until they get the new key.").into(),
            button: tr!("Make New Key"),
        };
        let dialog = cx.entity();
        ask(question, window, cx, move |window, cx| {
            window.close_dialog(cx);
            dialog.update(cx, |dialog, cx| {
                let renewed = dialog.workspace.read(cx).store.renew_mcp_key();
                dialog.error = renewed.err().map(|error| language::message(&error.message).into_owned());
                dialog.has_copied = false;
                McpServer::apply(&dialog.workspace, true, cx);
                cx.notify();
            });
        });
    }

    fn source(&self, source: &DataSource, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (colors, id) = (palette(cx), source.id);
        let (icon, color) = logo(source.engine, self.workspace.read(cx).is_mariadb(id), cx.theme().is_dark());
        let check = Checkbox::new(SharedString::from(id.to_string()))
            .label(source.name.clone())
            .checked(settings(cx).mcp.sources.contains(&id))
            .on_change(cx.listener(move |dialog, on: &bool, _, cx| dialog.lend(id, *on, cx)));
        let mark = source.color.map(|color| div().size(dp(8.)).rounded_full().bg(source_color(color)));
        h_flex()
            .h(dp(26.))
            .gap(dp(8.))
            .child(check)
            .child(icon.size(dp(14.)).text_color(color))
            .children(mark)
            .child(small_text(source.folder.clone(), colors.text_faint).truncate())
    }
}

fn claude_command(address: &str, key: &str) -> String {
    format!("claude mcp add --transport http --scope user ripgrip {address} --header \"Authorization: Bearer {key}\"")
}

/// The form that most other tools read.
fn json_settings(address: &str, key: &str) -> String {
    let server = json!({"type": "http", "url": address, "headers": {"Authorization": format!("Bearer {key}")}});
    serde_json::to_string_pretty(&json!({"mcpServers": {"ripgrip": server}})).expect("it is JSON already")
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

        let copy = |id: &'static str, label: &'static str, text: fn(&str, &str) -> String, cx: &mut Context<Self>| {
            let click = cx.listener(move |dialog, _, _, cx| {
                if let Some(port) = port {
                    dialog.copy(text, port, cx);
                }
            });
            Button::new(id).label(label).disabled(port.is_none()).on_click(click)
        };
        let buttons = h_flex()
            .gap(dp(8.))
            .child(copy("claude", tr!("Copy Claude Code Command"), claude_command, cx))
            .child(copy("json", tr!("Copy JSON"), json_settings, cx))
            .child(div().flex_1().children(self.has_copied.then(|| small_text(tr!("Copied"), colors.text_muted))))
            .child(
                Button::new("new-key")
                    .label(tr!("New Key…"))
                    .disabled(port.is_none())
                    .on_click(cx.listener(|dialog, _, window, cx| dialog.ask_for_new_key(window, cx))),
            );
        v_flex()
            .text_size(TEXT)
            .gap(dp(12.))
            .child(h_flex().justify_between().child(switch).children(address))
            .children(error)
            .when(!sources.is_empty(), |form| {
                let note = small_text(tr!("Query results are sent to the AI service"), colors.text_muted);
                form.child(v_flex().gap(dp(6.)).child(spoken(tr!("Read-only access"))).child(list).child(note))
            })
            .child(buttons)
    }
}
