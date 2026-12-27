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
use ripgrip_db::{AiAccess, DataSource};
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
pub struct AiTools {
    state: State,
    /// What the state is about.
    applied: AiAccess,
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

impl Global for AiTools {}

impl AiTools {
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
        let ai = settings(cx).ai.clone();
        if cx.global::<Self>().applied == ai && !anew {
            return;
        }
        let (backend, store) = (workspace.read(cx).backend.clone(), workspace.read(cx).store.clone());
        let key = if ai.is_on { store.ai_key() } else { Ok(String::new()) };
        let (state, key) = match key {
            Ok(key) => (if ai.is_on { State::Starting } else { State::Off }, key),
            // Nobody can get in without a key, but what runs has to end.
            Err(error) => (State::Failed(language::message(&error.message).into_owned()), String::new()),
        };
        let wanted = AiAccess { is_on: state == State::Starting, ..ai.clone() };
        let waits = wanted.is_on.then(|| Self::wait(&backend, wanted.clone(), key.clone(), workspace.clone(), cx));
        if waits.is_none() {
            drop(backend.lend(wanted, key));
        }
        cx.set_global(Self { state, applied: ai, _starting: waits });
    }

    fn wait(backend: &Backend, ai: AiAccess, key: String, workspace: Entity<Workspace>, cx: &mut App) -> Task<()> {
        let started = backend.lend(ai.clone(), key);
        cx.spawn(async move |cx| {
            let Ok(started) = started.await else { return };
            let state = match started {
                Ok(Some(port)) => State::On(port),
                Ok(None) => return,
                Err(error) if error.kind() == ErrorKind::AddrInUse => State::Failed(match ai.port {
                    Some(port) => tr!("Another program uses port {port}, maybe a second ripgrip", port),
                    None => tr!("No port is free for AI tools").into(),
                }),
                Err(error) => State::Failed(error.to_string()),
            };
            cx.update(|cx| {
                // The tools look for the app at the same place the next time.
                if let State::On(port) = state
                    && ai.port != Some(port)
                {
                    cx.global_mut::<Self>().applied.port = Some(port);
                    let _ = settings::change(&workspace, cx, |settings| settings.ai.port = Some(port));
                }
                cx.global_mut::<Self>().state = state;
            });
        })
    }
}

pub struct AiToolsDialog {
    workspace: Entity<Workspace>,
    error: Option<String>,
    /// What was copied last.
    copied: Option<&'static str>,
    _changes: [Subscription; 3],
}

impl AiToolsDialog {
    pub fn open(workspace: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
        let dialog = cx.new(|cx| Self {
            workspace: workspace.clone(),
            error: None,
            copied: None,
            _changes: [
                cx.observe_global::<AiTools>(|_, cx| cx.notify()),
                settings::observe(cx, |_, cx| cx.notify()),
                cx.observe(workspace, |_, _, cx| cx.notify()),
            ],
        });
        window.open_dialog(cx, move |window_dialog, _, cx| {
            let close = Button::new("close").label(tr!("Close")).primary();
            let close = dialog_button(close, |window, cx| window.close_dialog(cx));
            plain(window_dialog, dp(620.), cx)
                .title(tr!("AI Tools"))
                .child(dialog.clone())
                .footer(h_flex().justify_end().child(close))
        });
    }

    fn change(&mut self, change: impl FnOnce(&mut AiAccess), cx: &mut Context<Self>) {
        let saved = settings::change(&self.workspace, cx, |settings| change(&mut settings.ai));
        self.error = saved
            .err()
            .map(|error| tr!("The settings could not be saved: {error}", error = language::message(&error.message)));
        self.copied = None;
        cx.notify();
    }

    fn lend(&mut self, id: Uuid, is_lent: bool, cx: &mut Context<Self>) {
        // Those that are gone are dropped, so that they stay unknown if they come back from a file.
        let known: Vec<_> = self.workspace.read(cx).sources().iter().map(|source| source.id).collect();
        self.change(
            |ai| {
                ai.sources.retain(|id| known.contains(id));
                if is_lent {
                    ai.sources.insert(id)
                } else {
                    ai.sources.remove(&id)
                };
            },
            cx,
        );
    }

    /// Puts it on the clipboard, and not into the history of the app: it has the key in it.
    fn copy(&mut self, what: &'static str, text: fn(&str, &str) -> String, port: u16, cx: &mut Context<Self>) {
        match self.workspace.read(cx).store.ai_key() {
            Ok(key) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text(&ripgrip_mcp::address(port), &key)));
                self.copied = Some(what);
            }
            Err(error) => self.error = Some(language::message(&error.message).into_owned()),
        }
        cx.notify();
    }

    fn ask_for_new_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: tr!("Make New Key"),
            message: tr!("Every AI tool that is connected now loses its access, until it gets the new key.").into(),
            button: tr!("Make New Key"),
        };
        let dialog = cx.entity();
        ask(question, window, cx, move |window, cx| {
            window.close_dialog(cx);
            dialog.update(cx, |dialog, cx| {
                let renewed = dialog.workspace.read(cx).store.renew_ai_key();
                dialog.error = renewed.err().map(|error| language::message(&error.message).into_owned());
                dialog.copied = None;
                AiTools::apply(&dialog.workspace, true, cx);
                cx.notify();
            });
        });
    }

    fn source(&self, source: &DataSource, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (colors, id) = (palette(cx), source.id);
        let (icon, color) = logo(source.engine, self.workspace.read(cx).is_mariadb(id), cx.theme().is_dark());
        let check = Checkbox::new(SharedString::from(id.to_string()))
            .label(source.name.clone())
            .checked(settings(cx).ai.sources.contains(&id))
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

impl Render for AiToolsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (colors, state) = (palette(cx), AiTools::state(cx));
        let switch = Checkbox::new("ai-tools")
            .label(tr!("Let AI tools read data sources"))
            .checked(settings(cx).ai.is_on)
            .on_change(cx.listener(|dialog, on: &bool, _, cx| dialog.change(|ai| ai.is_on = *on, cx)));
        let message = match (&self.error, &state) {
            (Some(error), _) | (None, State::Failed(error)) => {
                icon_label(IconName::CircleAlert, error.clone(), colors.danger)
            }
            (None, State::Off) => icon_label(IconName::Info, tr!("No AI tool can reach ripgrip"), colors.text_muted),
            (None, State::Starting) => icon_label(IconName::Info, tr!("Starting…"), colors.text_muted),
            (None, State::On(port)) => {
                let address = ripgrip_mcp::address(*port);
                icon_label(IconName::Info, tr!("AI tools find ripgrip at {address}", address), colors.text_muted)
            }
        };
        // Otherwise the next start would fail as well.
        let is_blocked = matches!(state, State::Failed(_)) && settings(cx).ai.port.is_some();
        let other_port = is_blocked.then(|| {
            let choose = cx.listener(|dialog, _, _, cx| dialog.change(|ai| ai.port = None, cx));
            Button::new("other-port").label(tr!("Use Another Port")).on_click(choose)
        });

        let sources = self.workspace.read(cx).sources().iter().filter(|source| can_be_lent(source));
        let sources: Vec<_> = sources.cloned().collect();
        let rows: Vec<_> = sources.iter().map(|source| self.source(source, cx).into_any_element()).collect();
        let list = match rows.is_empty() {
            true => spoken(tr!("There are no data sources yet")).text_color(colors.text_muted).into_any_element(),
            false => v_flex().children(rows).into_any_element(),
        };
        let list = div()
            .id("sources")
            .h(dp(200.))
            .p(dp(8.))
            .border_1()
            .border_color(colors.border)
            .rounded(dp(6.))
            .overflow_y_scroll()
            .child(list);

        let port = if let State::On(port) = state { Some(port) } else { None };
        let copy = |id: &'static str, label: &'static str, text: fn(&str, &str) -> String, cx: &mut Context<Self>| {
            let click = cx.listener(move |dialog, _, _, cx| {
                if let Some(port) = port {
                    dialog.copy(id, text, port, cx);
                }
            });
            let label = if self.copied == Some(id) { tr!("Copied") } else { label };
            Button::new(id).label(label).disabled(port.is_none()).on_click(click)
        };
        let buttons = h_flex()
            .gap(dp(8.))
            .child(copy("claude", tr!("Copy Command for Claude Code"), claude_command, cx))
            .child(copy("json", tr!("Copy JSON for Other Tools"), json_settings, cx))
            .child(div().flex_1())
            .child(
                Button::new("new-key")
                    .label(tr!("New Key…"))
                    .disabled(port.is_none())
                    .on_click(cx.listener(|dialog, _, window, cx| dialog.ask_for_new_key(window, cx))),
            );
        let muted = |text: &'static str| spoken(text).text_color(colors.text_muted);
        v_flex()
            .text_size(TEXT)
            .gap(dp(10.))
            .child(switch)
            .child(h_flex().gap(dp(8.)).child(div().id("state").flex_1().child(message)).children(other_port))
            .child(div().id("warning").child(icon_label(
                IconName::TriangleAlert,
                tr!("What an AI tool reads is sent to its AI service. Only choose a database with personal data of \
                     customers if that is allowed."),
                colors.warning,
            )))
            .child(spoken(tr!("They may read these data sources, with all databases that the login can see:")))
            .child(list)
            .child(muted(tr!(
                "They cannot change anything. SQL Log shows what they have run, with the name of the tool."
            )))
            .child(buttons)
            .child(muted(tr!(
                "Run the command once in a terminal. It contains the key that lets your AI tools in, so do not pass \
                 it on."
            )))
    }
}
