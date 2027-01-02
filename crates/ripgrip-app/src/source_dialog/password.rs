//! Asks for what a server wants before it lets the user in.

use gpui_kit::{
    App, Context, Entity, Focusable as _, SharedString, WeakEntity, Window,
    assets::IconName,
    component::{WindowExt as _, input::InputState, v_flex},
    prelude::*,
};
use ripgrip_db::{Credentials, DataSource, Engine, MssqlLogin, Secret};

use super::{Confirmed, OnConfirm, form::keychain_checkbox};
use crate::{
    language::{self, tr},
    theme::{SMALL_TEXT, TEXT, dp, palette},
    widgets::{Question, ask_unexpectedly, dialog_footer, icon_label, plain, spoken, text_field},
};

/// Lets the user compare the fingerprint of an SSH server that `ssh` does not know.
pub fn ask_about_key(
    question: &str,
    window: &mut Window,
    cx: &mut App,
    on_yes: impl Fn(&mut Window, &mut App) + 'static,
) {
    let message = language::message(question).into_owned();
    let question = Question { title: tr!("Unknown SSH Server"), message, button: tr!("Connect") };
    ask_unexpectedly(question, window, cx, on_yes);
}

/// Asks for a password that is missing or was refused.
pub struct PasswordPrompt {
    source: DataSource,
    secret: Secret,
    /// Why the user has to type what is in a file.
    note: Option<String>,
    password: Entity<InputState>,
    on_confirm: OnConfirm,
}

impl PasswordPrompt {
    pub fn open(
        source: DataSource,
        secret: Secret,
        note: Option<String>,
        on_confirm: OnConfirm,
        window: &mut Window,
        cx: &mut App,
    ) -> WeakEntity<Self> {
        let title = match secret {
            Secret::Password => tr!("Password for {source}", source = source.name),
            Secret::Ssh => tr!("SSH Password for {source}", source = source.name),
        };
        let title = SharedString::from(title);
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let focus = password.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        let prompt = cx.new(|_| Self { source, secret, note, password, on_confirm });
        let opened = prompt.downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let (enter, click) = (prompt.clone(), prompt.clone());
            plain(dialog, dp(380.), cx)
                .title(title.clone())
                .child(prompt.clone())
                .on_ok(move |_, window, cx| {
                    Self::confirm(&enter, window, cx);
                    true
                })
                .footer(dialog_footer(tr!("OK"), true, move |window, cx| {
                    Self::confirm(&click, window, cx);
                    window.close_dialog(cx);
                }))
        });
        opened
    }

    fn confirm(prompt: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let this = prompt.read(cx);
        let mut passwords = Credentials::default();
        passwords.set(this.secret, Some(this.password.read(cx).value().to_string()));
        let confirmed = Confirmed { source: this.source.clone(), passwords, is_password: true };
        let on_confirm = this.on_confirm.clone();
        on_confirm(&confirmed, window, cx);
    }
}

impl Render for PasswordPrompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let DataSource { engine, user, save_password, ssh, mssql, .. } = &self.source;
        let place = match (self.secret, ssh) {
            (Secret::Ssh, Some(ssh)) if ssh.key_file.is_empty() => ssh.server.clone(),
            (Secret::Ssh, Some(ssh)) => tr!("Passphrase of the key {file}", file = ssh.key_file),
            _ if *engine == Engine::DynamoDb => tr!("The secret of the access key {key}", key = user),
            _ if mssql.login == MssqlLogin::ServicePrincipal => {
                tr!("The secret of the service principal {id}", id = user)
            }
            _ if user.is_empty() => self.source.address(),
            _ => tr!("{user} on {address}", user, address = self.source.address()),
        };
        let place = spoken(place).text_color(palette(cx).text_muted);
        let note = self.note.as_deref().map(|note| {
            icon_label(IconName::TriangleAlert, note.to_owned(), palette(cx).warning).text_size(SMALL_TEXT)
        });
        let save = cx.listener(|prompt, save: &bool, _, cx| {
            prompt.source.save_password = *save;
            cx.notify();
        });
        v_flex()
            .text_size(TEXT)
            .gap(dp(10.))
            .child(place)
            .children(note)
            .child(text_field(&self.password).aria_label(tr!("Password")))
            .child(keychain_checkbox(*save_password).on_change(save))
    }
}
