//! Shows the users and roles of a server, and changes them.

use std::collections::BTreeSet;

use gpui_kit::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable as _, SharedString, Subscription, Task, Window,
    assets::IconName,
    component::{
        Disableable as _,
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{
    DataSource, Engine,
    grants::Grantee,
    roles::{Entrance, Flag, Holding, MAX_HOLDINGS, Passwords, Role, RoleDraft, Roles},
};

use crate::{
    backend::{Backend, Command},
    change_dialog::{ChangeDialog, ChangeForm, Look},
    editor::SqlEditor,
    language::{self, tr},
    search_list::search_row,
    source_dialog::row,
    theme::{dp, palette},
    widgets::{icon_button, icon_label, small_text, spinner, spoken},
    workspace::Workspace,
};

pub struct RolesForm {
    source: DataSource,
    backend: Backend,
    /// As they are on the server. `None` while they are read.
    roles: Option<Result<Roles, SharedString>>,
    /// As the user wants them, without those that belong to the server.
    drafts: Vec<RoleDraft>,
    selected: usize,
    name: Entity<InputState>,
    host: Entity<InputState>,
    password: Entity<InputState>,
    /// What the selected one owns and may do.
    holdings: Entity<SqlEditor>,
    _typed: [Subscription; 3],
    _loading: Task<()>,
    _reading: Option<Task<()>>,
}

impl RolesForm {
    pub fn open(
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = tr!("Users and Roles of {name}", name = source.title());
        let look = Look { title, button: tr!("Apply"), width: dp(860.), preview_height: dp(84.) };
        let form = cx.new(|cx| Self::new(source.clone(), workspace, window, cx));
        ChangeDialog::open(look, form, source, workspace, on_done, window, cx);
    }

    fn new(source: DataSource, workspace: &Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let backend = workspace.read(cx).backend.clone();
        let job = backend.roles(&source);
        let loading = cx.spawn_in(window, async move |form, cx| {
            let Ok(result) = job.await else { return };
            let _ = form.update_in(cx, |form: &mut Self, window, cx| {
                if let Ok(roles) = &result {
                    form.drafts = roles.list.iter().filter(|role| !role.is_builtin).map(RoleDraft::from).collect();
                }
                form.roles = Some(result.map_err(|error| error.message.into()));
                form.select(0, window, cx);
            });
        });
        let mut field = |is_secret| cx.new(|cx| InputState::new(window, cx).masked(is_secret));
        let (name, host, password) = (field(false), field(false), field(true));
        let follow = |field: &Entity<InputState>, change: fn(&mut RoleDraft, String), cx: &mut Context<Self>| {
            cx.subscribe(field, move |form: &mut Self, field, event, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(draft) = form.drafts.get_mut(form.selected)
                {
                    change(draft, field.read(cx).value().to_string());
                    cx.notify();
                }
            })
        };
        let typed = [
            follow(&name, |draft, text| rename(draft, text.trim()), cx),
            follow(
                &host,
                |draft, text| {
                    if let Grantee::User { host, .. } = &mut draft.grantee {
                        text.trim().clone_into(host);
                    }
                },
                cx,
            ),
            follow(&password, |draft, text| draft.password = text, cx),
        ];
        let holdings =
            cx.new(|cx| SqlEditor::viewer(source.id, source.engine, workspace, window, cx).wrap_lines(window, cx));
        Self {
            source,
            backend,
            roles: None,
            drafts: Vec::new(),
            selected: 0,
            name,
            host,
            password,
            holdings,
            _typed: typed,
            _loading: loading,
            _reading: None,
        }
    }

    fn roles(&self) -> &[Role] {
        self.roles.as_ref().and_then(|roles| roles.as_ref().ok()).map_or(&[], |roles| &roles.list)
    }

    /// Those of SQL Server that have no user in this database.
    fn logins(&self) -> Option<&[String]> {
        self.roles.as_ref()?.as_ref().ok().map(|roles| &roles.logins[..])
    }

    fn changes(&self, passwords: Passwords) -> Vec<String> {
        let Some(Ok(roles)) = &self.roles else { return Vec::new() };
        roles.statements(self.source.engine, &self.drafts, passwords)
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = index;
        self._reading = None;
        cx.notify();
        let Some(draft) = self.drafts.get(index) else { return };
        let (name, host) = match &draft.grantee {
            Grantee::Everyone => unreachable!("PUBLIC is no role"),
            Grantee::Role(name) => (name.clone(), String::new()),
            Grantee::User { name, host } => (name.clone(), host.clone()),
        };
        for (field, text) in [(&self.name, name), (&self.host, host), (&self.password, draft.password.clone())] {
            field.update(cx, |field, cx| field.set_value(text, window, cx));
        }
        let hint = if draft.is_new { "" } else { tr!("Stays as it is") };
        self.password.update(cx, |field, cx| field.set_placeholder(hint, window, cx));
        self.holdings.update(cx, |holdings, cx| holdings.set_text(String::new(), window, cx));
        if draft.is_new {
            return self.name.focus_handle(cx).focus(window, cx);
        }
        let job = self.backend.holdings(&self.source, draft.grantee.clone());
        self._reading = Some(cx.spawn_in(window, async move |form, cx| {
            let Ok(result) = job.await else { return };
            let text = match result {
                Ok(holdings) => shown(&holdings),
                Err(error) => format!("-- {}", language::message(&error.message)),
            };
            let _ = form.update_in(cx, |form, window, cx| {
                form.holdings.update(cx, |holdings, cx| holdings.set_text(text, window, cx));
                form._reading = None;
                cx.notify();
            });
        }));
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drafts.push(RoleDraft::new(self.source.engine));
        self.select(self.drafts.len() - 1, window, cx);
    }

    /// One that exists stays in the list, so that this can be taken back.
    fn drop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.drafts.get_mut(self.selected) else { return };
        if draft.is_new {
            self.drafts.remove(self.selected);
            self.select(self.selected.min(self.drafts.len().saturating_sub(1)), window, cx);
        } else {
            draft.is_dropped = !draft.is_dropped;
            cx.notify();
        }
    }

    fn list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let rows = self.drafts.iter().enumerate().map(|(index, draft)| {
            let role = self.roles().iter().find(|role| !draft.is_new && role.grantee == draft.grantee);
            let is_same = role.is_some_and(|role| *draft == RoleDraft::from(role));
            let can_login = draft.flags.contains(&Flag::Login);
            let color = match () {
                () if draft.is_dropped => colors.danger,
                () if !is_same => colors.accent,
                () if can_login => colors.text,
                () => colors.text_muted,
            };
            let name = if is_unnamed(draft) { tr!("New user").to_owned() } else { draft.grantee.label() };
            let label = SharedString::from(name);
            search_row(index, label.clone(), index == self.selected, cx)
                .on_click(cx.listener(move |form, _, window, cx| form.select(index, window, cx)))
                .child(
                    gpui_kit::component::Icon::new(if can_login { IconName::User } else { IconName::Users })
                        .text_color(color),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(color)
                        .when(draft.is_dropped, |name| name.line_through())
                        .child(label),
                )
        });
        v_flex().id("roles").flex_1().min_h_0().overflow_y_scroll().children(rows.collect::<Vec<_>>())
    }

    fn form(&self, draft: &RoleDraft, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let engine = self.source.engine;
        let is_fixed = self.source.read_only || draft.is_dropped;
        let field = |state: &Entity<InputState>, label: &'static str, is_fixed: bool| {
            row(label, Input::new(state).aria_label(label).disabled(is_fixed))
        };
        let has_host = matches!(draft.grantee, Grantee::User { .. });
        let entrance = self.roles().iter().find(|role| !draft.is_new && role.grantee == draft.grantee);
        let entrance = entrance.map(|role| &role.entrance);
        let is_only_role = entrance == Some(&Entrance::Closed);
        // A database of SQL Server that has the password itself always lets its user in.
        let is_always_open = engine == Engine::SqlServer && entrance == Some(&Entrance::Itself);
        let login_hint = match entrance {
            _ if engine != Engine::SqlServer => None,
            None => self.logins().filter(|logins| !logins.is_empty()).map(|logins| {
                tr!(
                    "Without a password, it uses the login with its name. Free logins: {names}",
                    names = logins.join(", ")
                )
            }),
            Some(Entrance::Login(login)) if draft.is_dropped => {
                Some(tr!("The login {name} stays, as other databases may use it", name = login))
            }
            Some(Entrance::Login(login)) => {
                Some(tr!("The password and this belong to the login {name}, in all databases", name = login))
            }
            Some(_) => None,
        };

        let flags = Flag::all(engine).iter().enumerate().map(|(index, flag)| {
            let flag = *flag;
            Checkbox::new(("flag", index))
                .label(flag_label(flag))
                .checked(draft.flags.contains(&flag))
                .disabled(is_fixed || is_only_role || is_always_open)
                .on_change(
                    cx.listener(move |form, on: &bool, _, cx| form.toggle(|draft| &mut draft.flags, flag, *on, cx)),
                )
        });
        let flags = h_flex().flex_wrap().gap_x(dp(16.)).gap_y(dp(4.)).children(flags);

        let others = self.roles().iter().filter(|role| role.can_have_members && role.grantee != draft.grantee);
        let others = others.enumerate().map(|(index, role)| {
            let role = role.grantee.clone();
            Checkbox::new(("role", index))
                .label(role.label())
                .checked(draft.member_of.contains(&role))
                .disabled(is_fixed)
                .on_change(cx.listener(move |form, on: &bool, _, cx| {
                    form.toggle(|draft| &mut draft.member_of, role.clone(), *on, cx);
                }))
        });
        let others: Vec<_> = others.collect();
        let member_of = (!others.is_empty()).then(|| {
            let list = h_flex()
                .id("member-of")
                .max_h(dp(76.))
                .overflow_y_scroll()
                .flex_wrap()
                .gap_x(dp(16.))
                .gap_y(dp(4.))
                .children(others);
            let hint = tr!("MySQL uses the rights of a role after SET ROLE, which can stand in the startup SQL");
            let hint = (engine == Engine::Mysql).then(|| small_text(hint, colors.text_muted));
            row(tr!("Member of"), v_flex().gap(dp(4.)).child(list).children(hint)).items_start()
        });

        let holdings = match (&self._reading, draft.is_new) {
            (_, true) => None,
            (Some(_), _) => Some(h_flex().h_full().justify_center().child(spinner(cx)).into_any_element()),
            (None, _) => Some(self.holdings.clone().into_any_element()),
        };
        let holdings = holdings.map(|holdings| {
            let holdings = div().flex_1().min_h_0().rounded(dp(6.)).overflow_hidden().bg(colors.island).child(holdings);
            v_flex().flex_1().min_h_0().gap(dp(4.)).child(small_text(tr!("Rights"), colors.text_muted)).child(holdings)
        });
        v_flex()
            .size_full()
            .gap(dp(8.))
            .child(field(&self.name, tr!("Name"), is_fixed || !draft.is_new))
            .when(has_host, |form| form.child(field(&self.host, tr!("Host"), is_fixed || !draft.is_new)))
            .when(!is_only_role, |form| form.child(field(&self.password, tr!("Password"), is_fixed)))
            .child(row(
                "",
                v_flex()
                    .gap(dp(4.))
                    .child(flags)
                    .children(login_hint.map(|hint| small_text(hint, colors.text_muted).whitespace_normal())),
            ))
            .children(member_of)
            .children(holdings)
            .into_any_element()
    }

    fn toggle<T: Ord>(
        &mut self,
        set: impl Fn(&mut RoleDraft) -> &mut BTreeSet<T>,
        value: T,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(draft) = self.drafts.get_mut(self.selected) {
            let set = set(draft);
            if on {
                set.insert(value)
            } else {
                set.remove(&value)
            };
            cx.notify();
        }
    }
}

fn rename(draft: &mut RoleDraft, to: &str) {
    if let Grantee::Role(name) | Grantee::User { name, .. } = &mut draft.grantee {
        to.clone_into(name);
    }
}

fn is_unnamed(draft: &RoleDraft) -> bool {
    matches!(&draft.grantee, Grantee::Role(name) | Grantee::User { name, .. } if name.is_empty())
}

fn flag_label(flag: Flag) -> &'static str {
    match flag {
        Flag::Login => tr!("Can log in"),
        Flag::CreateDatabases => tr!("Can create databases"),
        Flag::CreateRoles => tr!("Can create roles"),
        Flag::Superuser => tr!("Superuser"),
        Flag::Replication => tr!("Can replicate"),
        Flag::BypassRowSecurity => tr!("Sees rows that row security hides"),
        Flag::Inherit => tr!("Has the rights of its roles"),
    }
}

fn shown(holdings: &[Holding]) -> String {
    let mut lines: Vec<String> = holdings
        .iter()
        .map(|holding| match holding {
            Holding::Owner(name) => format!("-- {}", tr!("Owner of {name}", name)),
            Holding::Grant(sql) => format!("{sql};"),
        })
        .collect();
    if lines.is_empty() {
        lines.push(format!("-- {}", tr!("No rights of its own")));
    }
    if lines.len() == MAX_HOLDINGS {
        lines.push(format!("-- {}", tr!("There are more")));
    }
    lines.join("\n")
}

impl ChangeForm for RolesForm {
    fn statements(&self, _: &App) -> Result<Vec<String>, SharedString> {
        let engine = self.source.engine;
        if self.source.read_only {
            return Err(tr!("{name} is read-only", name = self.source.title()).into());
        }
        if self.drafts.iter().any(is_unnamed) {
            return Err(tr!("Type a name for the new user").into());
        }
        // PostgreSQL lets nobody in without a password, unless its settings say so.
        let is_open = |draft: &&RoleDraft| {
            engine == Engine::Mysql && draft.is_new && draft.password.is_empty() && draft.flags.contains(&Flag::Login)
        };
        if let Some(draft) = self.drafts.iter().find(is_open) {
            let name = draft.grantee.label();
            return Err(tr!("Type a password for {name}. Without one, anybody could log in", name).into());
        }
        let has_login = |name: &str| self.logins().is_some_and(|logins| logins.iter().any(|login| login == name));
        for draft in self.drafts.iter().filter(|draft| engine == Engine::SqlServer && draft.is_new) {
            let name = draft.grantee.label();
            match (draft.flags.contains(&Flag::Login), draft.password.is_empty(), has_login(&name)) {
                (true, true, false) => {
                    return Err(tr!("Type a password for {name}, or the name of a login that is there", name).into());
                }
                (true, false, true) => {
                    return Err(
                        tr!("The login {name} is there already. Leave the password empty to use it", name).into()
                    );
                }
                _ => {}
            }
        }
        let statements = self.changes(Passwords::Hidden);
        if statements.is_empty() { Err(tr!("Nothing has changed yet").into()) } else { Ok(statements) }
    }

    fn command(&self, _: Vec<String>, _: &App) -> Command {
        // The dialog shows them without the passwords.
        Command::Execute(self.changes(Passwords::Real))
    }

    fn first_field(&self, _: &App) -> Option<FocusHandle> {
        None
    }
}

impl Render for RolesForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let draft = self.drafts.get(self.selected).cloned();
        let can_change = !self.source.read_only && matches!(self.roles, Some(Ok(_)));
        let add = icon_button(IconName::Plus, tr!("New User or Role"), can_change, cx)
            .on_click(cx.listener(|form, _, window, cx| form.add(window, cx)));
        let (icon, label) = match &draft {
            Some(draft) if draft.is_dropped => (IconName::Undo2, tr!("Keep It")),
            _ => (IconName::Trash, tr!("Drop")),
        };
        let drop = icon_button(icon, label, can_change && draft.is_some(), cx)
            .on_click(cx.listener(|form, _, window, cx| form.drop(window, cx)));
        let left = v_flex()
            .w(dp(230.))
            .h_full()
            .flex_none()
            .gap(dp(4.))
            .child(h_flex().gap(dp(4.)).child(add).child(drop))
            .child(self.list(cx));
        let right = match (&self.roles, draft) {
            (None, _) => h_flex().size_full().justify_center().child(spinner(cx)).into_any_element(),
            (Some(Err(error)), _) => icon_label(IconName::CircleAlert, error.clone(), colors.danger).into_any_element(),
            (_, Some(draft)) => self.form(&draft, cx),
            (_, None) => spoken(tr!("There are no users yet")).into_any_element(),
        };
        let right = div().flex_1().min_w_0().h_full().child(right);
        h_flex().items_stretch().h(dp(430.)).gap(dp(16.)).child(left).child(right)
    }
}
