//! The settings of one data source, on a few pages.

use std::path::PathBuf;

use gpui_kit::{
    AnyElement, App, Context, Div, Entity, FocusHandle, Focusable as _, Role, SharedString, Subscription, Task, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        Disableable as _,
        button::Button,
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState, TextareaState},
        tooltip::Tooltip,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{
    Credentials, DataSource, Depth, Engine, MongoLogin, MongoOptions, MssqlLogin, MssqlOptions, NamePattern, ReadsFrom,
    Result, SourceColor, Ssh, Times, TlsFiles, TlsMode, UrlExtras,
};

use super::{Confirmed, ask_about_key, color_name, row};
use crate::{
    action::grouped,
    backend::{Backend, Tested},
    files::{choose_file, choose_files, choose_folder},
    language::{self, counted, isolation_label, time_span, tr},
    theme::{self, SMALL_TEXT, TEXT, code_font, dp, palette},
    widgets::{choice, dialog_button, icon_label, spoken, tab, text_area, text_field, with_help},
};

/// Parts of the form, as all of it together would be longer than the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    General,
    Network,
    Options,
}

/// The settings of one data source.
pub struct SourceForm {
    backend: Backend,
    /// As it was when the form was made.
    saved: DataSource,
    /// Everything that is not in one of the text fields.
    source: DataSource,
    /// What the untouched fields say. That can be a bit different from what is saved.
    untouched: DataSource,
    /// The name follows the other fields until the user types one.
    named: bool,
    /// An existing password is never shown, so these start out empty.
    password_typed: bool,
    ssh_password_typed: bool,
    pub page: Page,
    fields: Fields,
    comment: Entity<TextareaState>,
    /// The SQL files that this stands for, one path in each line.
    files: Entity<TextareaState>,
    /// Several lines, as a comment in SQL ends with its line.
    startup: Entity<TextareaState>,
    url: Entity<InputState>,
    /// How many letters the URL had before the last change.
    url_length: usize,
    url_note: Option<UrlNote>,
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
    schemas: Entity<InputState>,
    databases: Entity<InputState>,
    /// The name of the database, or its file, number or region.
    database: Entity<InputState>,
    tenant: Entity<InputState>,
    login_database: Entity<InputState>,
    replica_set: Entity<InputState>,
    tls_ca: Entity<InputState>,
    tls_certificate: Entity<InputState>,
    tls_key: Entity<InputState>,
    ssh_server: Entity<InputState>,
    ssh_port: Entity<InputState>,
    ssh_local_port: Entity<InputState>,
    ssh_key: Entity<InputState>,
    /// The password for the server, or the passphrase of the key file.
    ssh_password: Entity<InputState>,
}

/// What there is to say about the URL that the user typed.
enum UrlNote {
    /// The options that this app does not know.
    Unused(Vec<String>),
    Problem(String),
}

enum Test {
    None,
    Running(#[expect(dead_code, reason = "dropping it stops the test")] Task<()>),
    Done(Result<Tested>),
}

impl SourceForm {
    pub fn new(
        source: DataSource,
        is_new: bool,
        backend: Backend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let has_passwords = !is_new || backend.shares_passwords(source.id);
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
            schemas: field(source.schemas.text()),
            databases: field(source.databases.text()),
            database: field(&source.database),
            tenant: field(&source.mssql.tenant),
            login_database: field(&source.mongo.login_database),
            replica_set: field(&source.mongo.replica_set),
            tls_ca: field(&source.tls_files.ca),
            tls_certificate: field(&source.tls_files.certificate),
            tls_key: field(&source.tls_files.key),
            ssh_server: field(ssh.address().0),
            ssh_port: field(ssh.address().1.unwrap_or_default()),
            ssh_local_port: field(&ssh.local_port.map(|port| port.to_string()).unwrap_or_default()),
            ssh_key: field(&ssh.key_file),
            ssh_password: field(""),
        };
        for (field, hint) in [
            (&fields.aws_profile, tr!("Default profile")),
            (&fields.time_zone, tr!("Time zone of the server")),
            (&fields.schemas, tr!("All")),
            (&fields.databases, tr!("All")),
            (&fields.tenant, tr!("Tenant of the server")),
            (&fields.login_database, tr!("Auto")),
            (&fields.replica_set, tr!("Optional")),
            (&fields.tls_ca, tr!("Certificates of the system")),
            (&fields.tls_certificate, tr!("Optional")),
            (&fields.ssh_server, "user@host"),
            (&fields.ssh_port, tr!("Auto")),
            (&fields.ssh_local_port, tr!("Auto")),
            (&fields.ssh_key, tr!("Default keys")),
        ] {
            field.update(cx, |field, cx| field.set_placeholder(hint, window, cx));
        }
        for field in [&fields.password, &fields.ssh_password] {
            field.update(cx, |field, cx| {
                field.set_masked(true, window, cx);
                field.set_placeholder(if has_passwords { tr!("<unchanged>") } else { "" }, window, cx);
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
            &fields.schemas,
            &fields.databases,
            &fields.database,
            &fields.tenant,
            &fields.login_database,
            &fields.replica_set,
            &fields.tls_ca,
            &fields.tls_certificate,
            &fields.tls_key,
            &fields.ssh_server,
            &fields.ssh_port,
            &fields.ssh_local_port,
            &fields.ssh_key,
            &fields.ssh_password,
        ];
        let typed = all.map(|field| {
            cx.subscribe_in(field, window, move |form, field, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    form.named |= *field == form.fields.name;
                    form.password_typed |= *field == form.fields.password;
                    form.ssh_password_typed |= *field == form.fields.ssh_password;
                    if has_passwords && *field == form.fields.ssh_key {
                        let hint = if form.has_new_ssh_password(cx) { "" } else { tr!("<unchanged>") };
                        form.fields.ssh_password.update(cx, |field, cx| field.set_placeholder(hint, window, cx));
                    }
                    form.changed(window, cx);
                }
            })
        });
        let url = cx.new(|cx| InputState::new(window, cx).placeholder("mysql://user@host:3306/shop"));
        let mut lines = |text: &str| {
            let text = text.to_owned();
            cx.new(|cx| TextareaState::new(window, cx).default_value(text))
        };
        let (comment, startup) = (lines(&source.comment), lines(&source.startup));
        let files = lines(&source.files_text());
        let url_typed = cx.subscribe_in(&url, window, |form, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => form.url_typed(window, cx),
            // What cannot be read stays, so that the user can correct it.
            InputEvent::Blur if !matches!(form.url_note, Some(UrlNote::Problem(_))) => form.show_url(window, cx),
            _ => {}
        });
        let comment_typed = cx.subscribe(&comment, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let startup_typed = cx.subscribe_in(&startup, window, |form, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                form.changed(window, cx);
            }
        });
        let files_typed = cx.subscribe_in(&files, window, |form, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                form.changed(window, cx);
            }
        });
        let mut form = Self {
            backend,
            saved: source.clone(),
            untouched: source.clone(),
            named: !source.name.is_empty(),
            source,
            password_typed: false,
            ssh_password_typed: false,
            page: Page::General,
            fields,
            comment,
            files,
            startup,
            url,
            url_length: 0,
            url_note: None,
            test: Test::None,
            _subscriptions: typed.into_iter().chain([url_typed, comment_typed, files_typed, startup_typed]).collect(),
        };
        form.show_hints(window, cx);
        form.changed(window, cx);
        form.untouched = form.settings(cx);
        form
    }

    pub fn first_field(&self, cx: &App) -> FocusHandle {
        let field = match self.source.engine {
            _ if self.source.joins => &self.fields.name,
            _ if self.source.is_written() => return self.files.focus_handle(cx),
            engine if engine.is_file() || engine == Engine::DynamoDb => &self.fields.database,
            _ => &self.fields.host,
        };
        field.focus_handle(cx)
    }

    pub fn is_changed(&self, cx: &App) -> bool {
        self.password_typed || self.ssh_password_typed || self.settings(cx) != self.untouched
    }

    pub fn confirmed(&self, cx: &App) -> Confirmed {
        Confirmed { source: self.settings(cx), passwords: self.passwords(cx), is_password: false }
    }

    /// The data source as it is in the form now.
    pub fn settings(&self, cx: &App) -> DataSource {
        let text = |field: &Entity<InputState>| field.read(cx).value().to_string();
        let mut source = self.source.clone();
        source.name = text(&self.fields.name);
        source.database = text(&self.fields.database);
        source.comment = self.comment.read(cx).value().trim_end().to_owned();
        if source.is_written() {
            source.set_files(&self.files.read(cx).value());
        }
        if source.engine.is_relational() {
            source.startup = self.startup.read(cx).value().trim().to_owned();
        }
        if source.engine.is_file() {
            // Also a tunnel, as the dialog does not show it for a file.
            (source.times.connect, source.ssh) = (None, None);
        }
        if !source.engine.stays_connected() {
            (source.times.keep_alive, source.times.idle) = (None, None);
        }
        if !source.engine.is_file() {
            let host = text(&self.fields.host).trim().to_owned();
            // The URL of an IPv6 address needs the brackets, but the name of a server has none.
            let address = host.strip_prefix('[').and_then(|host| host.strip_suffix(']'));
            let address = address.filter(|address| !address.contains(','));
            source.host = address.map(str::to_owned).unwrap_or(host);
            source.port = text(&self.fields.port).trim().parse().unwrap_or(source.engine.default_port());
            source.user = text(&self.fields.user);
            source.aws_profile = text(&self.fields.aws_profile).trim().to_owned();
            source.time_zone = text(&self.fields.time_zone).trim().to_owned();
            source.schemas = NamePattern::new(&text(&self.fields.schemas));
            source.databases = NamePattern::new(&text(&self.fields.databases));
            source.tls_files = TlsFiles {
                ca: text(&self.fields.tls_ca).trim().to_owned(),
                certificate: text(&self.fields.tls_certificate).trim().to_owned(),
                key: text(&self.fields.tls_key).trim().to_owned(),
            };
            let server = text(&self.fields.ssh_server).trim().to_owned();
            let key_file = text(&self.fields.ssh_key).trim().to_owned();
            // The dialog does not show what was typed there for another engine or host.
            let has_ssh = !server.is_empty() && source.engine != Engine::DynamoDb && source.socket().is_none();
            let port = |field| text(field).trim().parse::<u16>().ok().filter(|port| *port > 0);
            let ssh = Ssh::at(&server, port(&self.fields.ssh_port));
            source.ssh = has_ssh.then(|| Ssh { key_file, local_port: port(&self.fields.ssh_local_port), ..ssh });
        }
        source.mongo = match source.engine {
            Engine::MongoDb => MongoOptions {
                login_database: text(&self.fields.login_database).trim().to_owned(),
                replica_set: text(&self.fields.replica_set).trim().to_owned(),
                is_direct: source.mongo.is_direct && !source.is_cluster && !source.has_several_hosts(),
                ..source.mongo
            },
            _ => MongoOptions::default(),
        };
        source.mssql = match source.engine {
            Engine::SqlServer => {
                let login = source.mssql.login;
                if !login.has_user() {
                    source.user.clear();
                }
                let is_app = login.has_app();
                MssqlOptions {
                    login,
                    tenant: if is_app { text(&self.fields.tenant).trim().to_owned() } else { String::new() },
                }
            }
            _ => MssqlOptions::default(),
        };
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
        self.ssh_password_typed || self.saved.ssh.as_ref().is_some_and(|old| old.key_file.is_empty() == has_key)
    }

    fn has_ssh_key(&self, cx: &App) -> bool {
        !self.fields.ssh_key.read(cx).value().trim().is_empty()
    }

    pub fn is_complete(&self, cx: &App) -> bool {
        // Nobody should think that such an address is in use.
        let wrong_port = self.port_problem(cx).or_else(|| self.ssh_port_problem(cx));
        if matches!(self.url_note, Some(UrlNote::Problem(_))) || wrong_port.is_some() {
            return false;
        }
        let source = self.settings(cx);
        let place = match source.engine {
            // AWS has one for everybody, and the profile can know the region.
            Engine::DynamoDb => return true,
            _ if source.joins => return true,
            _ if source.is_written() => source.files_text(),
            // Without a file, its tables are in memory.
            Engine::DuckDb => return true,
            engine if engine.is_file() => source.database,
            _ => source.host,
        };
        !place.trim().is_empty()
    }

    /// Whether the host is a file of MySQL. There is just one server behind it, so it needs no port.
    fn is_whole_socket(&self, cx: &App) -> bool {
        self.source.engine == Engine::Mysql && self.has_socket(cx)
    }

    fn has_socket(&self, cx: &App) -> bool {
        self.source.engine.has_sockets() && self.fields.host.read(cx).value().trim().starts_with('/')
    }

    fn port_problem(&self, cx: &App) -> Option<String> {
        let has_port = self.source.engine.default_port() != 0 && !self.source.is_cluster;
        let wrong = (has_port && !self.is_whole_socket(cx)).then(|| Self::wrong_port(&self.fields.port, cx)).flatten();
        // One of several hosts can have a port of its own.
        wrong.or_else(|| self.settings(cx).hosts().err().map(|error| error.message))
    }

    fn ssh_port_problem(&self, cx: &App) -> Option<String> {
        let fields = &self.fields;
        let has_ssh = self.pages(cx).contains(&Page::Network) && !fields.ssh_server.read(cx).value().trim().is_empty();
        let mut ports = [&fields.ssh_port, &fields.ssh_local_port].into_iter().filter(|_| has_ssh);
        ports.find_map(|port| Self::wrong_port(port, cx))
    }

    fn wrong_port(field: &Entity<InputState>, cx: &App) -> Option<String> {
        let port = field.read(cx).value();
        let port = port.trim();
        let is_port = port.is_empty() || port.parse::<u16>().is_ok_and(|port| port > 0);
        (!is_port).then(|| format!("{port} is not a port"))
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_url(window, cx);
        self.url_note = None;
        self.settle(window, cx);
    }

    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // An old test says nothing about changed settings.
        self.test = Test::None;
        if !self.named {
            let name = self.settings(cx).name;
            self.fields.name.update(cx, |field, cx| field.set_value(name, window, cx));
        }
        cx.notify();
    }

    fn set_engine(&mut self, engine: Engine, window: &mut Window, cx: &mut Context<Self>) {
        if engine != self.source.engine {
            let new = if self.source.is_written() { DataSource::of_files(engine) } else { DataSource::new(engine) };
            let DataSource { host, port, database, tls, .. } = new;
            let isolation = self.source.isolation.filter(|level| engine.isolations().contains(level));
            let (is_cluster, old) = (false, self.settings(cx));
            let (mongo, mssql) = (MongoOptions::default(), MssqlOptions::default());
            let source = DataSource { engine, host, port, database, tls, isolation, is_cluster, mongo, mssql, ..old };
            self.fill(source, window, cx);
            self.changed(window, cx);
        }
    }

    fn set_cluster(&mut self, is_cluster: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.source.is_cluster = is_cluster;
        // Nobody runs such a cluster without encryption.
        self.wants_tls(is_cluster);
        self.changed(window, cx);
    }

    fn set_login(&mut self, login: MongoLogin, window: &mut Window, cx: &mut Context<Self>) {
        self.source.mongo.login = login;
        self.wants_tls(login.wants_tls());
        self.changed(window, cx);
    }

    fn set_mssql_login(&mut self, login: MssqlLogin, window: &mut Window, cx: &mut Context<Self>) {
        self.source.mssql.login = login;
        // Tokens go nowhere else.
        if login.has_token() {
            self.source.tls = TlsMode::VerifyFull;
        }
        self.changed(window, cx);
    }

    fn wants_tls(&mut self, is_needed: bool) {
        if is_needed && !self.source.tls.insists() {
            self.source.tls = TlsMode::VerifyFull;
        }
    }

    /// Shows another place, but keeps the name and the options.
    fn fill(&mut self, source: DataSource, window: &mut Window, cx: &mut Context<Self>) {
        let fields = &self.fields;
        for (field, text) in [
            (&fields.host, source.host.clone()),
            (&fields.port, source.port.to_string()),
            (&fields.user, source.user.clone()),
            (&fields.database, source.database.clone()),
            (&fields.tenant, source.mssql.tenant.clone()),
            (&fields.login_database, source.mongo.login_database.clone()),
            (&fields.replica_set, source.mongo.replica_set.clone()),
            (&fields.tls_ca, source.tls_files.ca.clone()),
            (&fields.tls_certificate, source.tls_files.certificate.clone()),
            (&fields.tls_key, source.tls_files.key.clone()),
        ] {
            field.update(cx, |field, cx| field.set_value(text, window, cx));
        }
        self.source = source;
        self.show_hints(window, cx);
    }

    fn show_hints(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (fields, engine) = (&self.fields, self.source.engine);
        let database = match self.source.is_written() {
            true => DataSource::of_files(engine).first_schema(),
            false => database_hint(engine).to_owned(),
        };
        for (field, hint) in [
            (&fields.host, host_hint(engine).to_owned()),
            (&fields.user, user_hint(engine).to_owned()),
            (&fields.database, database),
        ] {
            field.update(cx, |field, cx| field.set_placeholder(hint, window, cx));
        }
        self.startup.update(cx, |field, cx| field.set_placeholder(startup_hint(engine), window, cx));
    }

    // ------------------------------------------------------------------------
    // The URL
    // ------------------------------------------------------------------------

    /// Brings the URL in line with the fields.
    fn show_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.settings(cx).url();
        self.url_length = url.chars().count();
        if *self.url.read(cx).value() != *url {
            self.url.update(cx, |field, cx| field.set_value(url, window, cx));
        }
    }

    /// Brings the fields in line with the URL.
    fn url_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.url.read(cx).value().to_string();
        let length = url.chars().count();
        let is_pasted = length > self.url_length + 1;
        self.url_length = length;
        self.url_note = None;
        let mut source = self.settings(cx);
        if !url.trim().is_empty() {
            match source.read_url(&url) {
                Ok(UrlExtras { password, unused }) => {
                    self.fill(source, window, cx);
                    if let Some(password) = password {
                        self.password_typed = true;
                        self.fields.password.update(cx, |field, cx| field.set_value(password, window, cx));
                    }
                    self.url_note = (!unused.is_empty()).then_some(UrlNote::Unused(unused));
                    // Whoever types it needs the letters to stay where they are. A pasted one is
                    // complete, and its password should not stay in sight.
                    if is_pasted {
                        self.show_url(window, cx);
                    }
                }
                Err(error) => self.url_note = Some(UrlNote::Problem(error.message)),
            }
        }
        self.settle(window, cx);
    }

    /// Adds to the files that this stands for.
    fn add_files(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let mut source = self.settings(cx);
        let new: Vec<_> = paths.iter().map(|path| path.to_string_lossy()).collect();
        source.set_files(&format!("{}\n{}", source.files_text(), new.join("\n")));
        self.files.update(cx, |files, cx| files.set_value(source.files_text(), window, cx));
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

    fn run_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The passwords only move with OK. Until then, they are where the saved settings say.
        let source = DataSource { save_password: self.saved.save_password, ..self.settings(cx) };
        let job = self.backend.test(&source, self.passwords(cx));
        self.test = Test::Running(cx.spawn_in(window, async move |form, cx| {
            if let Ok(result) = job.await {
                let _ = form.update_in(cx, |form, window, cx| {
                    if let Err(error) = &result
                        && let Some(fingerprint) = error.unknown_key().map(str::to_owned)
                    {
                        let form = cx.weak_entity();
                        ask_about_key(&error.message, window, cx, move |window, cx| {
                            let _ = form.update(cx, |form, cx| {
                                form.backend.accept_key(&fingerprint);
                                form.run_test(window, cx);
                            });
                        });
                    }
                    form.test = Test::Done(result);
                    cx.notify();
                });
            }
        }));
        cx.notify();
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn pages(&self, cx: &App) -> &'static [Page] {
        match self.source.engine {
            _ if self.source.joins || self.source.is_written() => &[Page::General],
            _ if self.has_socket(cx) => &[Page::General, Page::Options],
            engine if engine.is_file() || engine == Engine::DynamoDb => &[Page::General, Page::Options],
            _ => &[Page::General, Page::Network, Page::Options],
        }
    }

    fn general(&self, cx: &mut Context<Self>) -> Div {
        let fields = &self.fields;
        let colors = std::iter::once(None).chain(SourceColor::ALL.map(Some));
        let colors = colors.map(|color| self.color_choice(color, cx)).collect::<Vec<_>>();
        let name = h_flex()
            .gap(dp(12.))
            .child(div().flex_1().child(text_field(&fields.name).aria_label(tr!("Name"))))
            .child(h_flex().gap(dp(2.)).children(colors));
        let comment = lines(tr!("Comment"), &self.comment);
        let rows = v_flex().gap(dp(8.)).child(row(tr!("Name"), name));
        if self.source.joins {
            let example = "SELECT … FROM shop.orders o
JOIN crm.customers c ON c.id = o.customer_id";
            let example = spoken(example).font_family(code_font(cx)).text_color(palette(cx).text_muted);
            let explained = tr!(
                "The name of the data source goes in front of the table. Rows are read into a temporary database on \
                 this computer."
            );
            return rows.child(comment).child(row(tr!("Example"), with_help(example, explained, cx)));
        }
        let is_written = self.source.is_written();
        let engines = Engine::ALL.into_iter().filter(|engine| !is_written || engine.is_relational());
        let engine = choice(tr!("Database type"), engines, self.source.engine, |engine| engine.label().into(), {
            let form = cx.weak_entity();
            move |engine, window, cx| {
                let _ = form.update(cx, |form, cx| form.set_engine(engine, window, cx));
            }
        });
        let save = cx.listener(|form, save: &bool, _, cx| {
            form.source.save_password = *save;
            cx.notify();
        });
        let save = row("", keychain_checkbox(self.source.save_password).on_change(save));
        let rows = rows.child(row(tr!("Database type"), engine));
        if is_written {
            let has_schemas = !self.source.engine.is_file();
            return rows
                .child(row(tr!("SQL files"), self.file_list(cx)))
                .when(has_schemas, |rows| rows.child(input(tr!("Default schema"), &fields.database)))
                .child(comment);
        }
        let rows = match self.source.engine {
            engine if engine.is_file() => {
                rows.child(self.file(tr!("File"), &fields.database, cx)).children(self.url_row(cx))
            }
            Engine::DynamoDb => {
                let has_key = !fields.user.read(cx).value().is_empty();
                rows.child(input(tr!("Region"), &fields.database))
                    .when(!has_key, |rows| rows.child(input(tr!("AWS profile"), &fields.aws_profile)))
                    .child(input(tr!("Access key ID"), &fields.user))
                    .when(has_key, |rows| rows.child(input(tr!("Secret key"), &fields.password)).child(save))
                    .child(input(tr!("Endpoint"), &fields.host))
            }
            _ => {
                let is_cluster = self.source.is_cluster;
                let host = text_field(&fields.host).aria_label(tr!("Host"));
                let port =
                    text_field(&fields.port).aria_label(tr!("Port")).disabled(is_cluster || self.is_whole_socket(cx));
                let cluster = Checkbox::new("cluster")
                    .label(tr!("The name of a cluster (mongodb+srv)"))
                    .checked(is_cluster)
                    .on_change(cx.listener(|form, on: &bool, window, cx| form.set_cluster(*on, window, cx)));
                let login = self.source.mssql.login;
                let is_aws = self.source.mongo.login == MongoLogin::Aws;
                let has_key = !fields.user.read(cx).value().is_empty();
                let (user, password) = match login {
                    _ if is_aws => (tr!("Access key ID"), tr!("Secret key")),
                    MssqlLogin::ServicePrincipal => (tr!("Client ID"), tr!("Client secret")),
                    MssqlLogin::Browser => (tr!("Client ID"), tr!("Password")),
                    _ => (tr!("User"), tr!("Password")),
                };
                let database = if self.source.engine == Engine::Oracle { tr!("Service") } else { tr!("Database") };
                let has_password = if is_aws { has_key } else { self.source.takes_password() };
                rows.child(row(tr!("Host"), with_port(host, port)))
                    .when(self.source.engine == Engine::MongoDb, |rows| rows.child(row("", cluster)))
                    .when(is_aws && !has_key, |rows| rows.child(input(tr!("AWS profile"), &fields.aws_profile)))
                    .when(login.has_user(), |rows| rows.child(input(user, &fields.user)))
                    .when(has_password, |rows| rows.child(input(password, &fields.password)).child(save))
                    .child(input(database, &fields.database))
                    .children(self.url_row(cx))
            }
        };
        rows.child(comment)
    }

    fn file_list(&self, cx: &mut Context<Self>) -> Div {
        let form = cx.weak_entity();
        let folder = dialog_button(Button::new("add-folder").label(tr!("Add Folder…")), move |window, cx| {
            let _ = form.update(cx, |_, cx| {
                choose_folder(window, cx, |form, folder, window, cx| form.add_files(&[folder], window, cx));
            });
        });
        let form = cx.weak_entity();
        let files = dialog_button(Button::new("add-files").label(tr!("Add Files…")), move |window, cx| {
            let _ = form.update(cx, |_, cx| {
                choose_files(window, cx, |form, files, window, cx| form.add_files(&files, window, cx));
            });
        });
        let list = text_area(&self.files).aria_label(tr!("SQL files")).h(dp(90.)).text_size(TEXT);
        v_flex().gap(dp(8.)).child(list).child(h_flex().gap(dp(8.)).child(folder).child(files))
    }

    fn url_row(&self, cx: &App) -> Vec<Div> {
        let (colors, url) = (palette(cx), input("URL", &self.url));
        let problem = |text: String| icon_label(IconName::CircleAlert, text, colors.danger).into_any_element();
        let note = match &self.url_note {
            Some(UrlNote::Problem(text)) => problem(text.clone()),
            Some(UrlNote::Unused(options)) => {
                let text = tr!("Not used: {options}", options = options.join(", "));
                spoken(text).text_color(colors.text_muted).into_any_element()
            }
            None => match self.port_problem(cx) {
                Some(text) => problem(text),
                None => return vec![url],
            },
        };
        vec![url, row("", div().text_size(SMALL_TEXT).child(note))]
    }

    /// The ways to a server that is not open to everybody.
    fn network(&self, cx: &mut Context<Self>) -> Div {
        let fields = &self.fields;
        let set_mode = {
            let form = cx.weak_entity();
            move |mode, window: &mut Window, cx: &mut App| {
                let _ = form.update(cx, |form, cx| {
                    form.source.tls = mode;
                    form.changed(window, cx);
                });
            }
        };
        let label = |mode: TlsMode| language::message(mode.label()).into_owned().into();
        let tls = choice("TLS", self.source.engine.tls_modes(), self.source.tls, label, set_mode);
        let server = text_field(&fields.ssh_server).aria_label(tr!("SSH server"));
        let server_port = text_field(&fields.ssh_port).aria_label(tr!("SSH port"));
        let local_port = text_field(&fields.ssh_local_port).aria_label(tr!("Local port"));
        let problem = self.ssh_port_problem(cx).map(|text| {
            let problem = icon_label(IconName::CircleAlert, text, palette(cx).danger);
            row("", div().text_size(SMALL_TEXT).child(problem))
        });
        v_flex()
            .gap(dp(8.))
            .child(row(tr!("SSH server"), with_port(server, server_port)))
            .when(!fields.ssh_server.read(cx).value().trim().is_empty(), |rows| {
                let password = if self.has_ssh_key(cx) { tr!("Passphrase") } else { tr!("SSH password") };
                rows.child(self.file(tr!("SSH key"), &fields.ssh_key, cx))
                    .child(input(password, &fields.ssh_password))
                    .child(row(tr!("Local port"), div().w(dp(74.)).child(local_port)))
                    .children(problem)
            })
            .child(row("TLS", tls).mt(dp(8.)))
            .when(self.source.tls.verifies(), |rows| rows.child(self.file(tr!("CA certificate"), &fields.tls_ca, cx)))
            .when(self.source.tls.insists(), |rows| {
                rows.child(self.file(tr!("Client certificate"), &fields.tls_certificate, cx)).child(self.file(
                    tr!("Client key"),
                    &fields.tls_key,
                    cx,
                ))
            })
    }

    fn options(&self, cx: &mut Context<Self>) -> Div {
        let cx = &*cx;
        let (fields, engine) = (&self.fields, self.source.engine);
        let read_only = Checkbox::new("read-only").label(tr!("Read-only")).checked(self.source.read_only).on_change(
            cx.listener(|form, read_only: &bool, _, cx| {
                form.source.read_only = *read_only;
                form.settle_options(cx);
            }),
        );
        let asking = self.source.asks_before_changes;
        let asks = Checkbox::new("asks-before-changes").label(tr!("Ask before changes")).checked(asking).on_change(
            cx.listener(|form, asks: &bool, _, cx| {
                form.source.asks_before_changes = *asks;
                form.settle_options(cx);
            }),
        );
        let set_mode = {
            let form = cx.weak_entity();
            move |manual, _: &mut Window, cx: &mut App| {
                let _ = form.update(cx, |form, cx| {
                    form.source.manual_commit = manual;
                    form.settle_options(cx);
                });
            }
        };
        let label = |manual| if manual { tr!("Tx: Manual").into() } else { tr!("Tx: Auto").into() };
        let mode = choice(tr!("Transactions"), [false, true], self.source.manual_commit, label, set_mode);
        let set_isolation = {
            let form = cx.weak_entity();
            move |isolation, _: &mut Window, cx: &mut App| {
                let _ = form.update(cx, |form, cx| {
                    form.source.isolation = isolation;
                    form.settle_options(cx);
                });
            }
        };
        let levels = std::iter::once(None).chain(engine.isolations().iter().copied().map(Some));
        let label = |level| SharedString::from(isolation_label(level));
        let isolation = choice(tr!("Isolation Level"), levels, self.source.isolation, label, set_isolation);
        let connect = Self::time_choice(
            tr!("Connect timeout"),
            &[5, 10, 20, 30, 60, 120, 300],
            self.source.times.connect,
            |time| time.map_or_else(|| tr!("Default").into(), time_span),
            |times| &mut times.connect,
            cx,
        );
        let set_depth = {
            let form = cx.weak_entity();
            move |depth, _: &mut Window, cx: &mut App| {
                let _ = form.update(cx, |form, cx| {
                    form.source.depth = depth;
                    cx.notify();
                });
            }
        };
        let label = |depth| {
            let label = match depth {
                Depth::Automatic => tr!("Automatic"),
                Depth::Names => tr!("Names first"),
                Depth::Everything => tr!("Everything"),
            };
            label.into()
        };
        let depth = choice(tr!("Structure"), Depth::ALL, self.source.depth, label, set_depth);
        let limit = Self::time_choice(
            tr!("Time limit"),
            &[10, 30, 60, 300, 600, 1800, 3600],
            self.source.times.query,
            |limit| limit.map_or_else(|| tr!("No limit").into(), time_span),
            |times| &mut times.query,
            cx,
        );
        let keep_alive = Self::time_choice(
            tr!("Keep alive"),
            &[30, 60, 120, 300],
            self.source.times.keep_alive,
            |time| time.map_or_else(|| tr!("Off").into(), |time| tr!("Every {time}", time = time_span(time))),
            |times| &mut times.keep_alive,
            cx,
        );
        let disconnect = Self::time_choice(
            tr!("Auto-disconnect"),
            &[300, 600, 1800, 3600],
            self.source.times.idle,
            |time| {
                time.map_or_else(
                    || tr!("Not by itself").into(),
                    |time| tr!("After {time} without use", time = time_span(time)),
                )
            },
            |times| &mut times.idle,
            cx,
        );
        v_flex()
            .gap(dp(8.))
            .child(row("", read_only))
            .when(!self.source.read_only, |rows| rows.child(row("", asks)))
            .when(engine == Engine::MongoDb, |rows| rows.children(self.mongo_options(cx)))
            .when(engine == Engine::SqlServer, |rows| rows.children(self.mssql_options(cx)))
            .when(engine.has_transactions(), |rows| {
                let explained = tr!("With Tx: Manual, changes only stay after a commit");
                rows.child(row(tr!("Transactions"), with_help(mode, explained, cx)))
            })
            .when(!engine.isolations().is_empty(), |rows| rows.child(row(tr!("Isolation Level"), isolation)))
            .when(!engine.is_file(), |rows| {
                let explained =
                    tr!("By default 10 s to reach the server. PostgreSQL and DynamoDB have 30 s for the login.");
                rows.child(row(tr!("Connect timeout"), with_help(connect, explained, cx)))
            })
            .when(!engine.is_file() && engine.has_tables() && engine != Engine::DynamoDb, |rows| {
                let many = grouped(Depth::limit(engine) as u64);
                let many = match engine {
                    Engine::MongoDb => counted(many, "collection"),
                    _ => counted(many, "table"),
                };
                let explained = tr!("Automatic: with more than {many}, columns are loaded when a table is used", many);
                let pattern = |label, field| {
                    let field = div().flex_1().child(text_field(field).aria_label(label));
                    let explained = tr!("Such as app_*, public. With -*_old, these names are left out.");
                    row(label, with_help(field, explained, cx))
                };
                rows.child(row(tr!("Structure"), with_help(depth, explained, cx)))
                    .when(engine.has_databases(), |rows| rows.child(pattern(tr!("Databases"), &fields.databases)))
                    .child(pattern(tr!("Schemas"), &fields.schemas))
            })
            .child(row(tr!("Time limit"), with_help(limit, tr!("Not for exports and imports"), cx)))
            .when(engine.stays_connected(), |rows| {
                let explained = tr!("Not while there is an open transaction, a temporary table or a changed setting");
                let rows = rows.child(row(tr!("Keep alive"), keep_alive));
                rows.child(row(tr!("Auto-disconnect"), with_help(disconnect, explained, cx)))
            })
            .when(engine.has_time_zones(), |rows| rows.child(input(tr!("Time zone"), &fields.time_zone)))
            .when(engine.is_relational(), |rows| rows.child(lines(tr!("Startup SQL"), &self.startup)))
    }

    fn mongo_options(&self, cx: &Context<Self>) -> Vec<Div> {
        let (fields, options) = (&self.fields, &self.source.mongo);
        let set_login = {
            let form = cx.weak_entity();
            move |login, window: &mut Window, cx: &mut App| {
                let _ = form.update(cx, |form, cx| form.set_login(login, window, cx));
            }
        };
        let label = |login: MongoLogin| language::message(login.label()).into_owned().into();
        let login = choice(tr!("Login"), MongoLogin::ALL, options.login, label, set_login);
        let set_reads_from = {
            let form = cx.weak_entity();
            move |reads_from, window: &mut Window, cx: &mut App| {
                let _ = form.update(cx, |form, cx| {
                    form.source.mongo.reads_from = reads_from;
                    form.changed(window, cx);
                });
            }
        };
        let label = |reads_from: ReadsFrom| language::message(reads_from.label()).into_owned().into();
        let reads_from = choice(tr!("Read from"), ReadsFrom::ALL, options.reads_from, label, set_reads_from);
        let direct = Checkbox::new("direct").label(tr!("Only connect to this host")).checked(options.is_direct);
        let direct = direct.on_change(cx.listener(|form, direct: &bool, window, cx| {
            form.source.mongo.is_direct = *direct;
            form.changed(window, cx);
        }));

        let mut rows = vec![row(tr!("Login"), login)];
        if options.login == MongoLogin::Ldap && !self.source.tls.insists() {
            let warning = tr!("Without TLS, everybody on the way to the server can read the password.");
            let warning = icon_label(IconName::TriangleAlert, warning, palette(cx).warning);
            rows.push(row("", div().text_size(SMALL_TEXT).child(warning)));
        }
        if options.login.has_database() {
            rows.push(input(tr!("Login database"), &fields.login_database));
        }
        rows.push(input(tr!("Replica set"), &fields.replica_set));
        let explained = tr!("Changes always go to the primary.");
        rows.push(row(tr!("Read from"), with_help(reads_from, explained, cx)));
        let settings = self.settings(cx);
        if !settings.is_cluster && !settings.has_several_hosts() {
            let explained = tr!("Otherwise, the server can name others of its replica set, and the primary is used.");
            rows.push(row("", with_help(direct, explained, cx)));
        }
        rows
    }

    fn mssql_options(&self, cx: &Context<Self>) -> Vec<Div> {
        let set_login = {
            let form = cx.weak_entity();
            move |login, window: &mut Window, cx: &mut App| {
                let _ = form.update(cx, |form, cx| form.set_mssql_login(login, window, cx));
            }
        };
        let current = self.source.mssql.login;
        let label = |login: MssqlLogin| language::message(login.label()).into_owned().into();
        let login = choice(tr!("Login"), MssqlLogin::ALL, current, label, set_login);
        let explained = match current {
            MssqlLogin::Browser => {
                tr!("Needs an app in Microsoft Entra ID with the redirect URI http://localhost for desktop apps.")
            }
            _ => tr!("Azure CLI, browser and service principal are logins with Microsoft Entra ID."),
        };
        let mut rows = vec![row(tr!("Login"), with_help(login, explained, cx))];
        if current.has_app() {
            rows.push(input(tr!("Tenant ID"), &self.fields.tenant));
        }
        rows
    }

    /// One of the [`Times`]. `None` is always there.
    fn time_choice(
        name: &'static str,
        times: &[u32],
        current: Option<u32>,
        label: impl Fn(Option<u64>) -> String + 'static,
        time: fn(&mut Times) -> &mut Option<u32>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let form = cx.weak_entity();
        let options = std::iter::once(None).chain(times.iter().copied().map(Some));
        let label = move |time: Option<u32>| SharedString::from(label(time.map(u64::from)));
        choice(name, options, current, label, move |chosen, _, cx| {
            let _ = form.update(cx, |form, cx| {
                *time(&mut form.source.times) = chosen;
                cx.notify();
            });
        })
        .into_any_element()
    }

    fn settle_options(&mut self, cx: &mut Context<Self>) {
        self.test = Test::None;
        cx.notify();
    }

    fn file(&self, label: &'static str, field: &Entity<InputState>, cx: &mut Context<Self>) -> Div {
        let (form, chosen) = (cx.weak_entity(), field.clone());
        let browse = dialog_button(Button::new(label).label(tr!("Browse…")), move |window, cx| {
            let _ = form.update(cx, |_, cx| Self::browse(chosen.clone(), window, cx));
        });
        let path = text_field(field).aria_label(label);
        row(label, h_flex().gap(dp(8.)).child(div().flex_1().child(path)).child(browse))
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
            Test::Done(Err(error)) => icon_label(IconName::CircleAlert, error.message.clone(), colors.danger),
            Test::Done(Ok(Tested { server, connected, answered })) => {
                let (connected, answered) = (connected.as_millis(), answered.as_millis());
                let details =
                    tr!("{server}, connected in {connected} ms, answers in {answered} ms", server, connected, answered);
                v_flex()
                    .child(icon_label(IconName::Check, tr!("Connection works"), colors.success))
                    .child(spoken(details).text_size(SMALL_TEXT).text_color(colors.text_muted))
            }
        })
    }

    fn tab(&self, page: Page, current: Page, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let (title, icon, is_used) = match page {
            Page::General => (tr!("General"), IconName::Database, false),
            Page::Network => (tr!("SSH/TLS"), IconName::Lock, {
                let source = self.settings(cx);
                source.ssh.is_some() || source.tls != source.engine.default_tls()
            }),
            Page::Options => (tr!("Options"), IconName::Settings, false),
        };
        // This way, nobody has to look there to know that there is a tunnel.
        let tint = if is_used { colors.accent } else { colors.text_muted };
        tab(title.into(), icon, tint, title.into(), page == current, cx).on_click(cx.listener(move |form, _, _, cx| {
            form.page = page;
            cx.notify();
        }))
    }
}

impl Render for SourceForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pages = self.pages(cx);
        let page = if pages.contains(&self.page) { self.page } else { Page::General };
        let tabs = pages.iter().map(|other| self.tab(*other, page, cx).into_any_element()).collect::<Vec<_>>();
        let rows = match page {
            Page::General => self.general(cx),
            Page::Network => self.network(cx),
            Page::Options => self.options(cx),
        };
        let testing = matches!(self.test, Test::Running(_));
        let form = cx.weak_entity();
        let test = Button::new("test").label(tr!("Test Connection")).disabled(!self.is_complete(cx) || testing);
        let test = dialog_button(test, move |window, cx| {
            let _ = form.update(cx, |form, cx| form.run_test(window, cx));
        });
        v_flex()
            .size_full()
            .gap(dp(10.))
            .when(pages.len() > 1, |form| form.child(h_flex().gap(dp(4.)).children(tabs)))
            .child(
                div()
                    // Another page starts at its top.
                    .id(("page", page as usize))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    // The frame of a focused field stays in view as well.
                    .px(dp(3.))
                    .py(dp(2.))
                    .child(rows),
            )
            .when(!self.source.joins && !self.source.is_written(), |form| {
                let result = div().flex_1().min_w_0().children(self.test_result(cx));
                form.child(h_flex().flex_none().min_h(dp(34.)).gap(dp(12.)).child(test).child(result))
            })
    }
}

fn with_port(host: Input, port: Input) -> Div {
    let port = div().w(dp(74.)).child(port);
    h_flex().gap(dp(10.)).child(div().flex_1().child(host)).child(tr!("Port")).child(port)
}

fn input(label: &'static str, field: &Entity<InputState>) -> Div {
    row(label, text_field(field).aria_label(label))
}

fn lines(label: &'static str, field: &Entity<TextareaState>) -> Div {
    row(label, text_area(field).aria_label(label).h(dp(54.)).text_size(TEXT))
}

pub fn keychain_checkbox(checked: bool) -> Checkbox {
    Checkbox::new("save-password").label(tr!("Save passwords in the system keychain")).checked(checked)
}

fn host_hint(engine: Engine) -> &'static str {
    match engine {
        Engine::DynamoDb => tr!("AWS, or http://localhost:8000"),
        Engine::SqlServer => "localhost\\SQLEXPRESS",
        Engine::Postgres | Engine::Cockroach if cfg!(unix) => "localhost, /tmp",
        Engine::Mysql if cfg!(unix) => "localhost, /tmp/mysql.sock",
        Engine::MongoDb => "db1.example.com,db2.example.com",
        _ => "",
    }
}

fn startup_hint(engine: Engine) -> &'static str {
    match engine {
        Engine::Postgres | Engine::Cockroach => "SET ROLE reader",
        Engine::Redshift => "SET query_group TO reports",
        Engine::Mysql => "SET ROLE ALL",
        Engine::SqlServer => "SET LOCK_TIMEOUT 5000",
        Engine::DuckDb => "SET memory_limit = '4GB'",
        Engine::ClickHouse => "SET max_execution_time = 60",
        Engine::Oracle => "ALTER SESSION SET CURRENT_SCHEMA = shop",
        _ => "PRAGMA foreign_keys = ON",
    }
}

fn user_hint(engine: Engine) -> &'static str {
    if engine == Engine::DynamoDb { tr!("Instead of a profile") } else { "" }
}

fn database_hint(engine: Engine) -> &'static str {
    match engine {
        Engine::Redis => "0",
        Engine::DynamoDb => tr!("Region of the profile"),
        Engine::SqlServer => tr!("Default of the user"),
        Engine::MongoDb => tr!("All databases"),
        Engine::DuckDb => tr!("In memory"),
        Engine::Oracle => "ORCLPDB1",
        _ => "",
    }
}
