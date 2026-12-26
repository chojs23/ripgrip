//! The data source properties, and the prompt for a missing password.

use std::rc::Rc;

use gpui_kit::{
    App, Context, Div, Entity, Focusable as _, Role, SharedString, Subscription, Task, WeakEntity, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        Disableable as _, WindowExt as _,
        button::Button,
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        tooltip::Tooltip,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{Credentials, DataSource, Engine, Result, Secret, SourceColor, Ssh, TlsFiles};

use crate::{
    backend::Backend,
    files::choose_file,
    language::{self, tr},
    theme::{self, TEXT, code_font, dp, palette},
    widgets::{choice, dialog_button, dialog_footer, icon_label, plain, spoken},
};

/// The settings the user confirmed. Only holds the passwords that were typed.
pub struct Confirmed {
    pub source: DataSource,
    pub passwords: Credentials,
}

/// Receives the settings. This is not an event, because the dialog is gone before an
/// event could arrive.
pub type OnConfirm = Rc<dyn Fn(&Confirmed, &mut Window, &mut App)>;

pub struct SourceDialog {
    backend: Backend,
    on_confirm: OnConfirm,
    /// Everything that is not in one of the text fields.
    source: DataSource,
    /// The name follows the other fields until the user types one.
    named: bool,
    /// An existing password is never shown, so these start out empty.
    password_typed: bool,
    ssh_password_typed: bool,
    fields: Fields,
    test: Test,
    _subscriptions: Vec<Subscription>,
}

struct Fields {
    name: Entity<InputState>,
    host: Entity<InputState>,
    port: Entity<InputState>,
    user: Entity<InputState>,
    password: Entity<InputState>,
    aws_profile: Entity<InputState>,
    time_zone: Entity<InputState>,
    startup: Entity<InputState>,
    /// The name of the database, or its file, number or region.
    database: Entity<InputState>,
    tls_ca: Entity<InputState>,
    tls_certificate: Entity<InputState>,
    tls_key: Entity<InputState>,
    ssh_server: Entity<InputState>,
    ssh_key: Entity<InputState>,
    /// The password for the server, or the passphrase of the key file.
    ssh_password: Entity<InputState>,
}

enum Test {
    None,
    Running(#[expect(dead_code, reason = "dropping it stops the test")] Task<()>),
    Done(Result<()>),
}

impl SourceDialog {
    /// Starts with what is known already.
    pub fn create(source: DataSource, backend: Backend, on_confirm: OnConfirm, window: &mut Window, cx: &mut App) {
        Self::open(source, true, false, backend, on_confirm, window, cx);
    }

    pub fn edit(source: DataSource, backend: Backend, on_confirm: OnConfirm, window: &mut Window, cx: &mut App) {
        Self::open(source, false, true, backend, on_confirm, window, cx);
    }

    /// Starts a new data source with the settings of another one. The password is
    /// not copied, as the copy usually points to another server.
    pub fn duplicate(source: &DataSource, backend: Backend, on_confirm: OnConfirm, window: &mut Window, cx: &mut App) {
        let mut copy = source.clone();
        copy.id = DataSource::new(source.engine).id;
        copy.name = format!("{} [2]", source.name);
        Self::open(copy, true, true, backend, on_confirm, window, cx);
    }

    fn open(
        source: DataSource,
        is_new: bool,
        named: bool,
        backend: Backend,
        on_confirm: OnConfirm,
        window: &mut Window,
        cx: &mut App,
    ) {
        let joins = source.joins;
        let form = cx.new(|cx| Self::new(source, is_new, named, backend, on_confirm, window, cx));
        // The dialog takes the focus when it is first drawn, so this has to wait.
        let fields = &form.read(cx).fields;
        let engine = form.read(cx).source.engine;
        let has_host_first = !engine.is_file() && engine != Engine::DynamoDb;
        let first = match has_host_first {
            _ if joins => &fields.name,
            true => &fields.host,
            false => &fields.database,
        };
        let first = first.focus_handle(cx);
        window.defer(cx, move |window, cx| first.focus(window, cx));

        let title = if is_new { tr!("New Data Source") } else { tr!("Data Source Properties") };
        window.open_dialog(cx, move |dialog, _, cx| {
            let content = form.clone();
            plain(dialog, dp(500.), cx)
                .title(title)
                .child(form.clone())
                .on_ok(move |_, window, cx| Self::confirm(&content, window, cx))
        });
    }

    fn new(
        source: DataSource,
        is_new: bool,
        named: bool,
        backend: Backend,
        on_confirm: OnConfirm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ssh = source.ssh.clone().unwrap_or_default();
        let mut field = |text: &str| {
            let text = text.to_owned();
            cx.new(|cx| InputState::new(window, cx).default_value(text))
        };
        let fields = Fields {
            name: field(&source.name),
            host: field(&source.host),
            port: field(&source.port.to_string()),
            user: field(&source.user),
            password: field(""),
            aws_profile: field(&source.aws_profile),
            time_zone: field(&source.time_zone),
            startup: field(&source.startup),
            database: field(&source.database),
            tls_ca: field(&source.tls_files.ca),
            tls_certificate: field(&source.tls_files.certificate),
            tls_key: field(&source.tls_files.key),
            ssh_server: field(&ssh.server),
            ssh_key: field(&ssh.key_file),
            ssh_password: field(""),
        };
        for (field, hint) in [
            (&fields.host, host_hint(source.engine)),
            (&fields.user, user_hint(source.engine)),
            (&fields.aws_profile, tr!("One of ~/.aws/config, or the default if empty")),
            (&fields.database, database_hint(source.engine)),
            (&fields.time_zone, tr!("Empty for that of the server, or Asia/Seoul, +09:00")),
            (&fields.startup, startup_hint(source.engine)),
            (&fields.tls_ca, tr!("Empty for those of the system")),
            (&fields.tls_certificate, tr!("If the server asks for one")),
            (&fields.ssh_server, tr!("user@host, if the database is behind one")),
            (&fields.ssh_key, tr!("If it is not one of the usual keys")),
        ] {
            field.update(cx, |field, cx| field.set_placeholder(hint, window, cx));
        }
        for field in [&fields.password, &fields.ssh_password] {
            field.update(cx, |field, cx| {
                field.set_masked(true, window, cx);
                field.set_placeholder(if is_new { "" } else { tr!("<unchanged>") }, window, cx);
            });
        }
        let all = [
            &fields.name,
            &fields.host,
            &fields.port,
            &fields.user,
            &fields.password,
            &fields.aws_profile,
            &fields.time_zone,
            &fields.startup,
            &fields.database,
            &fields.tls_ca,
            &fields.tls_certificate,
            &fields.tls_key,
            &fields.ssh_server,
            &fields.ssh_key,
            &fields.ssh_password,
        ];
        let subscriptions = all.map(|field| {
            cx.subscribe_in(field, window, move |form, field, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    form.named |= *field == form.fields.name;
                    form.password_typed |= *field == form.fields.password;
                    form.ssh_password_typed |= *field == form.fields.ssh_password;
                    if !is_new && *field == form.fields.ssh_key {
                        let hint = if form.has_new_ssh_password(cx) { "" } else { tr!("<unchanged>") };
                        form.fields.ssh_password.update(cx, |field, cx| field.set_placeholder(hint, window, cx));
                    }
                    form.changed(window, cx);
                }
            })
        });
        let mut form = Self {
            backend,
            on_confirm,
            source,
            named,
            password_typed: false,
            ssh_password_typed: false,
            fields,
            test: Test::None,
            _subscriptions: subscriptions.into(),
        };
        form.changed(window, cx);
        form
    }

    /// The data source as it is in the form now.
    fn settings(&self, cx: &App) -> DataSource {
        let text = |field: &Entity<InputState>| field.read(cx).value().to_string();
        let mut source = self.source.clone();
        source.name = text(&self.fields.name);
        source.database = text(&self.fields.database);
        if source.engine.is_relational() {
            source.startup = text(&self.fields.startup).trim().to_owned();
        }
        if !source.engine.is_file() {
            source.host = text(&self.fields.host);
            source.port = text(&self.fields.port).trim().parse().unwrap_or(source.engine.default_port());
            source.user = text(&self.fields.user);
            source.aws_profile = text(&self.fields.aws_profile).trim().to_owned();
            source.time_zone = text(&self.fields.time_zone).trim().to_owned();
            source.tls_files = TlsFiles {
                ca: text(&self.fields.tls_ca).trim().to_owned(),
                certificate: text(&self.fields.tls_certificate).trim().to_owned(),
                key: text(&self.fields.tls_key).trim().to_owned(),
            };
            let server = text(&self.fields.ssh_server).trim().to_owned();
            let key_file = text(&self.fields.ssh_key).trim().to_owned();
            // The dialog of DynamoDB does not show what was typed there for another engine.
            let has_ssh = !server.is_empty() && source.engine != Engine::DynamoDb;
            source.ssh = has_ssh.then_some(Ssh { server, key_file });
        }
        if source.name.trim().is_empty() || !self.named {
            source.name = source.suggested_name();
        }
        source
    }

    fn passwords(&self, cx: &App) -> Credentials {
        let text = |field: &Entity<InputState>| field.read(cx).value().to_string();
        Credentials {
            password: self.password_typed.then(|| text(&self.fields.password)),
            ssh: self.has_new_ssh_password(cx).then(|| text(&self.fields.ssh_password)),
        }
    }

    /// Also if the old one was for something else. The server must not get the passphrase of
    /// a key file.
    fn has_new_ssh_password(&self, cx: &App) -> bool {
        let has_key = self.has_ssh_key(cx);
        self.ssh_password_typed || self.source.ssh.as_ref().is_some_and(|old| old.key_file.is_empty() == has_key)
    }

    fn has_ssh_key(&self, cx: &App) -> bool {
        !self.fields.ssh_key.read(cx).value().trim().is_empty()
    }

    fn is_complete(&self, cx: &App) -> bool {
        let source = self.settings(cx);
        let place = match source.engine {
            // AWS has one for everybody, and the profile can know the region.
            Engine::DynamoDb => return true,
            _ if source.joins => return true,
            engine if engine.is_file() => source.database,
            _ => source.host,
        };
        !place.trim().is_empty()
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // An old test says nothing about changed settings.
        self.test = Test::None;
        if !self.named {
            let name = self.settings(cx).name;
            self.fields.name.update(cx, |field, cx| field.set_value(name, window, cx));
        }
        cx.notify();
    }

    fn set_engine(&mut self, engine: Engine, window: &mut Window, cx: &mut Context<Self>) {
        if engine == self.source.engine {
            return;
        }
        let fresh = DataSource::new(engine);
        self.source.engine = engine;
        self.source.tls = fresh.tls;
        let fields = &self.fields;
        for (field, text) in
            [(&fields.host, fresh.host), (&fields.port, fresh.port.to_string()), (&fields.database, String::new())]
        {
            field.update(cx, |field, cx| field.set_value(text, window, cx));
        }
        for (field, hint) in [
            (&fields.host, host_hint(engine)),
            (&fields.user, user_hint(engine)),
            (&fields.database, database_hint(engine)),
            (&fields.startup, startup_hint(engine)),
        ] {
            field.update(cx, |field, cx| field.set_placeholder(hint, window, cx));
        }
        self.changed(window, cx);
    }

    /// Lets the user choose a file for one of the fields.
    fn browse(field: Entity<InputState>, window: &Window, cx: &mut Context<Self>) {
        choose_file(window, cx, move |form, path, window, cx| {
            let path = path.to_string_lossy().into_owned();
            field.update(cx, |field, cx| field.set_value(path, window, cx));
            form.changed(window, cx);
        });
    }

    fn run_test(&mut self, cx: &mut Context<Self>) {
        let job = self.backend.test(&self.settings(cx), self.passwords(cx));
        self.test = Test::Running(cx.spawn(async move |form, cx| {
            if let Ok(result) = job.await {
                let _ = form.update(cx, |form, cx| {
                    form.test = Test::Done(result);
                    cx.notify();
                });
            }
        }));
        cx.notify();
    }

    /// Hands over the settings. Returns whether the dialog can close.
    fn confirm(form: &Entity<Self>, window: &mut Window, cx: &mut App) -> bool {
        let this = form.read(cx);
        let complete = this.is_complete(cx);
        if complete {
            let (confirmed, on_confirm) =
                (Confirmed { source: this.settings(cx), passwords: this.passwords(cx) }, this.on_confirm.clone());
            on_confirm(&confirmed, window, cx);
        }
        complete
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn rows(&self, cx: &mut Context<Self>) -> Div {
        let fields = &self.fields;
        let input = |label: &'static str, state| row(label, Input::new(state).aria_label(label));
        let colors = std::iter::once(None).chain(SourceColor::ALL.map(Some));
        let colors = colors.map(|color| self.color_choice(color, cx)).collect::<Vec<_>>();
        let colors = row(tr!("Color"), h_flex().gap(dp(4.)).children(colors));
        if self.source.joins {
            let muted = palette(cx).text_muted;
            let explained =
                tr!("Queries here can join the tables of all other data sources. The name of the data source goes in \
                 front of the table:");
            let example = "SELECT … FROM shop.orders o\nJOIN crm.customers c ON c.id = o.customer_id";
            let place = tr!("What a query needs is read into a temporary database on this computer.");
            let texts = v_flex()
                .gap(dp(8.))
                .text_color(muted)
                .child(spoken(explained))
                .child(div().font_family(code_font(cx)).child(spoken(example)))
                .child(spoken(place));
            return v_flex().gap(dp(8.)).child(input(tr!("Name"), &fields.name)).child(colors).child(texts);
        }
        let engine = choice(tr!("Database type"), Engine::ALL, self.source.engine, |engine| engine.label().into(), {
            let form = cx.weak_entity();
            move |engine, window, cx| {
                let _ = form.update(cx, |form, cx| form.set_engine(engine, window, cx));
            }
        });
        let rows =
            v_flex().gap(dp(8.)).child(input(tr!("Name"), &fields.name)).child(row(tr!("Database type"), engine));
        let form = cx.weak_entity();
        let file = |label: &'static str, state: &Entity<InputState>| {
            let (form, field) = (form.clone(), state.clone());
            let browse = dialog_button(Button::new(label).label(tr!("Browse…")), move |window, cx| {
                let _ = form.update(cx, |_, cx| Self::browse(field.clone(), window, cx));
            });
            let path = Input::new(state).aria_label(label);
            row(label, h_flex().gap(dp(8.)).child(div().flex_1().child(path)).child(browse))
        };
        let rows = if self.source.engine.is_file() {
            rows.child(file(tr!("File"), &fields.database))
        } else {
            let tls = choice(
                "TLS",
                self.source.engine.tls_modes(),
                self.source.tls,
                |mode| language::message(mode.label()).into_owned().into(),
                {
                    let form = cx.weak_entity();
                    move |mode, window, cx| {
                        let _ = form.update(cx, |form, cx| {
                            form.source.tls = mode;
                            form.changed(window, cx);
                        });
                    }
                },
            );
            let save = cx.listener(|form, save: &bool, _, cx| {
                form.source.save_password = *save;
                cx.notify();
            });
            let save = row("", keychain_checkbox(self.source.save_password).on_change(save));
            if self.source.engine == Engine::DynamoDb {
                let has_key = !fields.user.read(cx).value().is_empty();
                rows.child(input(tr!("Region"), &fields.database))
                    .when(!has_key, |rows| rows.child(input(tr!("AWS profile"), &fields.aws_profile)))
                    .child(input(tr!("Access key ID"), &fields.user))
                    .when(has_key, |rows| rows.child(input(tr!("Secret key"), &fields.password)).child(save))
                    .child(input(tr!("Endpoint"), &fields.host))
            } else {
                rows.child(input(tr!("Host"), &fields.host))
                    .child(input(tr!("Port"), &fields.port))
                    .child(input(tr!("User"), &fields.user))
                    .child(input(tr!("Password"), &fields.password))
                    .child(save)
                    .child(input(tr!("Database"), &fields.database))
                    .child(row("TLS", tls))
                    .when(self.source.tls.verifies(), |rows| rows.child(file(tr!("CA certificate"), &fields.tls_ca)))
                    .when(self.source.tls.insists(), |rows| {
                        let certificate = file(tr!("Client certificate"), &fields.tls_certificate);
                        rows.child(certificate).child(file(tr!("Client key"), &fields.tls_key))
                    })
                    .child(input(tr!("SSH server"), &fields.ssh_server))
                    .when(!fields.ssh_server.read(cx).value().trim().is_empty(), |rows| {
                        let password = if self.has_ssh_key(cx) { tr!("Passphrase") } else { tr!("SSH password") };
                        rows.child(file(tr!("SSH key"), &fields.ssh_key)).child(input(password, &fields.ssh_password))
                    })
                    .when(self.source.engine.has_time_zones(), |rows| {
                        rows.child(input(tr!("Time zone"), &fields.time_zone))
                    })
            }
        };
        let rows = rows
            .when(self.source.engine.is_relational(), |rows| rows.child(input(tr!("Startup SQL"), &fields.startup)));
        let read_only = Checkbox::new("read-only").label(tr!("Read-only")).checked(self.source.read_only).on_change(
            cx.listener(|form, read_only: &bool, _, cx| {
                form.source.read_only = *read_only;
                cx.notify();
            }),
        );
        rows.child(colors).child(row("", read_only))
    }

    fn color_choice(&self, color: Option<SourceColor>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let label = SharedString::from(color_name(color));
        let chosen = self.source.color == color;
        let dot = div().size(dp(14.)).rounded_full().map(|dot| match color {
            Some(color) => dot.bg(theme::source_color(color)),
            None => dot.border_1().border_color(colors.text_faint),
        });
        let tooltip = label.clone();
        div()
            .id(label.clone())
            .role(Role::RadioButton)
            .aria_label(label)
            .aria_selected(chosen)
            .test_support()
            .flex()
            .items_center()
            .justify_center()
            .size(dp(22.))
            .rounded_full()
            .border_2()
            .border_color(if chosen { colors.accent } else { gpui_kit::transparent_black() })
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .on_click(cx.listener(move |form, _, _, cx| {
                form.source.color = color;
                cx.notify();
            }))
            .child(dot)
    }

    fn test_result(&self, cx: &App) -> Option<Div> {
        let colors = palette(cx);
        Some(match &self.test {
            Test::None => return None,
            Test::Running(_) => icon_label(IconName::RefreshCw, tr!("Connecting…"), colors.text_muted),
            Test::Done(Ok(())) => icon_label(IconName::Check, tr!("Connection works"), colors.success),
            Test::Done(Err(error)) => icon_label(IconName::CircleAlert, error.message.clone(), colors.danger),
        })
    }
}

impl Render for SourceDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let complete = self.is_complete(cx);
        let testing = matches!(self.test, Test::Running(_));
        let form = cx.weak_entity();
        let tested = form.clone();
        let test = Button::new("test").label(tr!("Test Connection")).disabled(!complete || testing);
        let test = dialog_button(test, move |_, cx| {
            let _ = tested.update(cx, |form, cx| form.run_test(cx));
        });
        let buttons = dialog_footer(tr!("OK"), complete, move |window, cx| {
            if form.upgrade().is_none_or(|form| Self::confirm(&form, window, cx)) {
                window.close_dialog(cx);
            }
        });
        v_flex().text_size(TEXT).gap(dp(12.)).child(self.rows(cx)).children(self.test_result(cx)).child(
            h_flex().pt(dp(4.)).when(!self.source.joins, |row| row.child(test)).child(div().flex_1()).child(buttons),
        )
    }
}

/// What kind of database it is.
pub fn kind_name(source: &DataSource) -> &'static str {
    if source.joins { tr!("several data sources") } else { source.engine.label() }
}

pub fn color_name(color: Option<SourceColor>) -> &'static str {
    match color {
        None => tr!("No color"),
        Some(SourceColor::Red) => tr!("Red"),
        Some(SourceColor::Orange) => tr!("Orange"),
        Some(SourceColor::Green) => tr!("Green"),
        Some(SourceColor::Blue) => tr!("Blue"),
        Some(SourceColor::Violet) => tr!("Violet"),
    }
}

/// A field with its name in front of it.
pub fn row(label: &'static str, field: impl IntoElement) -> Div {
    h_flex().gap(dp(12.)).child(div().w(dp(112.)).flex_none().child(label)).child(div().flex_1().min_w_0().child(field))
}

fn keychain_checkbox(checked: bool) -> Checkbox {
    Checkbox::new("save-password").label(tr!("Save passwords in the system keychain")).checked(checked)
}

fn host_hint(engine: Engine) -> &'static str {
    match engine {
        Engine::DynamoDb => tr!("http://localhost:8000, or AWS if empty"),
        Engine::SqlServer => tr!("localhost, or localhost\\SQLEXPRESS"),
        _ => "",
    }
}

fn startup_hint(engine: Engine) -> &'static str {
    match engine {
        Engine::Postgres => tr!("Runs in every new session, such as SET ROLE reader"),
        Engine::Mysql => tr!("Runs in every new session, such as SET ROLE ALL"),
        Engine::SqlServer => tr!("Runs in every new session, such as SET LOCK_TIMEOUT 5000"),
        _ => tr!("Runs in every new session, such as PRAGMA foreign_keys = ON"),
    }
}

fn user_hint(engine: Engine) -> &'static str {
    if engine == Engine::DynamoDb { tr!("In place of a profile") } else { "" }
}

fn database_hint(engine: Engine) -> &'static str {
    match engine {
        Engine::Redis => tr!("A number, 0 if empty"),
        Engine::DynamoDb => tr!("eu-west-1, or that of the profile if empty"),
        Engine::SqlServer => tr!("That of the user if empty"),
        Engine::MongoDb => tr!("All databases if empty"),
        _ => "",
    }
}

/// Asks for a password that is missing or was refused.
pub struct PasswordPrompt {
    source: DataSource,
    secret: Secret,
    password: Entity<InputState>,
    on_confirm: OnConfirm,
}

impl PasswordPrompt {
    pub fn open(
        source: DataSource,
        secret: Secret,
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
        let prompt = cx.new(|_| Self { source, secret, password, on_confirm });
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
        let (confirmed, on_confirm) = (Confirmed { source: this.source.clone(), passwords }, this.on_confirm.clone());
        on_confirm(&confirmed, window, cx);
    }
}

impl Render for PasswordPrompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let DataSource { engine, user, host, port, save_password, ssh, .. } = &self.source;
        let place = match (self.secret, ssh) {
            (Secret::Ssh, Some(ssh)) if ssh.key_file.is_empty() => ssh.server.clone(),
            (Secret::Ssh, Some(ssh)) => tr!("Passphrase of the key {file}", file = ssh.key_file),
            _ if *engine == Engine::DynamoDb => tr!("The secret of the access key {key}", key = user),
            _ if user.is_empty() => format!("{host}:{port}"),
            _ => tr!("{user} on {address}", user, address = format!("{host}:{port}")),
        };
        let place = spoken(place).text_color(palette(cx).text_muted);
        let save = cx.listener(|prompt, save: &bool, _, cx| {
            prompt.source.save_password = *save;
            cx.notify();
        });
        v_flex()
            .text_size(TEXT)
            .gap(dp(10.))
            .child(place)
            .child(Input::new(&self.password).aria_label(tr!("Password")))
            .child(keychain_checkbox(*save_password).on_change(save))
    }
}
