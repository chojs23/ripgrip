//! The form for the proxy.

use gpui_kit::{
    App, Context, Entity, Focusable as _, Subscription, WeakEntity, Window,
    component::{
        WindowExt as _,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{Proxy, ProxyKind};

use crate::{
    language::tr,
    settings::settings,
    settings_dialog::SettingsDialog,
    source_dialog::row,
    theme::{SMALL_TEXT, TEXT, dp, palette},
    widgets::{choice, dialog_footer, plain, spoken},
};

pub struct ProxyDialog {
    settings: WeakEntity<SettingsDialog>,
    kind: Option<ProxyKind>,
    host: Entity<InputState>,
    port: Entity<InputState>,
    user: Entity<InputState>,
    /// An existing password is never shown, so this starts out empty.
    password: Entity<InputState>,
    password_typed: bool,
    except: Entity<InputState>,
    _typed: Vec<Subscription>,
}

impl ProxyDialog {
    pub fn open(settings: WeakEntity<SettingsDialog>, window: &mut Window, cx: &mut App) {
        let form = cx.new(|cx| Self::new(settings, window, cx));
        let focus = form.read(cx).host.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        window.open_dialog(cx, move |dialog, _, cx| {
            let content = form.clone();
            plain(dialog, dp(460.), cx)
                .title(tr!("Proxy"))
                .child(form.clone())
                .on_ok(move |_, _, cx| Self::confirm(&content, cx))
        });
    }

    fn new(dialog: WeakEntity<SettingsDialog>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let now = settings(cx).proxy.clone();
        let hint = if now.as_ref().is_some_and(|proxy| !proxy.user.is_empty()) { tr!("<unchanged>") } else { "" };
        // Nobody opens this to have none.
        let proxy = now.unwrap_or_default();
        let port = if proxy.port == 0 { String::new() } else { proxy.port.to_string() };
        let mut field = |text: String, hint: &str| {
            let hint = hint.to_owned();
            cx.new(|cx| InputState::new(window, cx).default_value(text).placeholder(hint))
        };
        let (host, port) = (field(proxy.host, "proxy.example.com"), field(port, &usual_port(proxy.kind).to_string()));
        let (user, password) = (field(proxy.user, tr!("If it asks for one")), field(String::new(), hint));
        let except = field(proxy.except, "example.com, 10.*");
        password.update(cx, |field, cx| field.set_masked(true, window, cx));
        let typed = [&host, &port, &user, &password, &except].map(|field| {
            cx.subscribe(field, |form: &mut Self, field, event, cx| {
                if matches!(event, InputEvent::Change) {
                    form.password_typed |= field == form.password;
                    cx.notify();
                }
            })
        });
        let kind = Some(proxy.kind);
        Self { settings: dialog, kind, host, port, user, password, password_typed: false, except, _typed: typed.into() }
    }

    /// What is in the form, or nothing if a part is missing.
    fn proxy(&self, cx: &App) -> Option<Option<Proxy>> {
        let text = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let Some(kind) = self.kind else { return Some(None) };
        let host = text(&self.host);
        let port = text(&self.port);
        let port = if port.is_empty() { usual_port(kind) } else { port.parse().ok().filter(|port| *port > 0)? };
        let is_name = !host.is_empty() && !host.contains(['/', ' ']);
        is_name.then(|| Some(Proxy { kind, host, port, user: text(&self.user), except: text(&self.except) }))
    }

    /// Returns whether the dialog can close.
    fn confirm(form: &Entity<Self>, cx: &mut App) -> bool {
        let this = form.read(cx);
        let Some(proxy) = this.proxy(cx) else { return false };
        let password = this.password_typed.then(|| this.password.read(cx).value().to_string());
        let _ = this.settings.clone().update(cx, |settings, cx| settings.set_proxy(proxy, password, cx));
        true
    }
}

const fn usual_port(kind: ProxyKind) -> u16 {
    match kind {
        ProxyKind::Socks5 => 1080,
        ProxyKind::Http => 8080,
    }
}

impl Render for ProxyDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = |label: &'static str, state| row(label, Input::new(state).aria_label(label));
        let form = cx.weak_entity();
        let kinds = [None, Some(ProxyKind::Socks5), Some(ProxyKind::Http)];
        let name = |kind| match kind {
            None => tr!("None").into(),
            Some(ProxyKind::Socks5) => "SOCKS5".into(),
            Some(ProxyKind::Http) => "HTTP".into(),
        };
        let kind = choice(tr!("Type of the proxy"), kinds, self.kind, name, move |kind, window, cx| {
            let _ = form.update(cx, |form, cx| {
                form.kind = kind;
                let port = kind.map(|kind| usual_port(kind).to_string()).unwrap_or_default();
                form.port.update(cx, |field, cx| field.set_placeholder(port, window, cx));
                cx.notify();
            });
        });
        let form = cx.entity();
        let buttons = dialog_footer(tr!("OK"), self.proxy(cx).is_some(), move |window, cx| {
            if Self::confirm(&form, cx) {
                window.close_dialog(cx);
            }
        });
        let notes = [
            tr!("Open connections stay as they are. This computer itself is always reached directly."),
            tr!("With SSH, the settings of ~/.ssh/config count instead."),
            tr!("DynamoDB needs an HTTP proxy."),
        ];
        let notes =
            v_flex().gap(dp(4.)).text_size(SMALL_TEXT).text_color(palette(cx).text_muted).children(notes.map(spoken));
        v_flex()
            .text_size(TEXT)
            .gap(dp(8.))
            .child(row(tr!("Type"), div().flex().child(kind)))
            .when(self.kind.is_some(), |rows| {
                rows.child(input(tr!("Host"), &self.host))
                    .child(input(tr!("Port"), &self.port))
                    .child(input(tr!("User"), &self.user))
                    .when(!self.user.read(cx).value().trim().is_empty(), |rows| {
                        rows.child(input(tr!("Password"), &self.password))
                    })
                    .child(input(tr!("Not for"), &self.except))
                    .child(notes)
            })
            .child(buttons.pt(dp(4.)))
    }
}
