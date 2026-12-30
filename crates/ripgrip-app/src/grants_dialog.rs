//! Shows who may do what with something in a database, and changes it.

use gpui_kit::{
    App, Context, Entity, FocusHandle, Focusable as _, SharedString, Subscription, Task, Window,
    assets::IconName,
    component::{
        Disableable as _,
        checkbox::Checkbox,
        h_flex,
        input::{InputEvent, InputState},
        tooltip::Tooltip,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{
    DataSource,
    grants::{Grantee, Grants, Right, Securable, Through, Wishes},
};

use crate::{
    change_dialog::{ChangeDialog, ChangeForm, Look},
    language::tr,
    search_list::{self, Key, search_row},
    settings,
    theme::{dp, palette},
    widgets::{choice, icon_label, small_text, spinner, spoken, text_button, text_field},
    workspace::Workspace,
};

pub struct GrantsForm {
    source: DataSource,
    /// The tables of a schema of PostgreSQL have rights of their own. Changes of all places run
    /// together.
    places: Vec<Place>,
    shown: usize,
    grantee: Option<Grantee>,
    search: Entity<InputState>,
    _typed: Subscription,
    _loading: Vec<Task<()>>,
}

struct Place {
    on: Securable,
    /// `None` while they are read.
    grants: Option<Result<Grants, SharedString>>,
    wishes: Wishes,
}

impl Place {
    fn grants(&self) -> Option<&Grants> {
        self.grants.as_ref()?.as_ref().ok()
    }

    fn right(&self, grantee: &Grantee, privilege: &str) -> Right {
        let wish = self.wishes.get(&(grantee.clone(), privilege.to_owned())).copied();
        wish.or_else(|| Some(self.grants()?.right(grantee, privilege))).unwrap_or_default()
    }
}

/// MySQL has it for a whole place, so "All" leaves it out.
const GRANT_OPTION: &str = "GRANT OPTION";

impl GrantsForm {
    pub fn open(
        on: Securable,
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(String, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let name = match &on {
            Securable::Server => source.title(),
            Securable::Database(name) | Securable::Schema(name) | Securable::TablesOf(name) => name.clone(),
            Securable::Object(object) => object.name.clone(),
        };
        let title = tr!("Permissions on {name}", name);
        let width = dp(if Grants::can_deny(source.engine) { 960. } else { 820. });
        let look = Look { title, button: tr!("Apply"), width, preview_height: dp(96.) };
        let form = cx.new(|cx| Self::new(on, source.clone(), workspace, window, cx));
        ChangeDialog::open(
            look,
            form,
            source,
            workspace,
            move |window, cx| on_done(name.clone(), window, cx),
            window,
            cx,
        );
    }

    fn new(
        on: Securable,
        source: DataSource,
        workspace: &Entity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tables = match &on {
            Securable::Schema(schema) if source.engine.is_postgres_like() => Some(Securable::TablesOf(schema.clone())),
            _ => None,
        };
        let places: Vec<Place> = [Some(on), tables]
            .into_iter()
            .flatten()
            .map(|on| Place { on, grants: None, wishes: Wishes::new() })
            .collect();
        let backend = workspace.read(cx).backend.clone();
        let loading = places.iter().enumerate().map(|(index, place)| {
            let job = backend.grants(&source, place.on.clone());
            cx.spawn(async move |form, cx| {
                let Ok(result) = job.await else { return };
                let _ = form.update(cx, |form: &mut Self, cx| {
                    form.places[index].grants = Some(result.map_err(|error| error.message.into()));
                    form.keep_grantee(cx);
                    cx.notify();
                });
            })
        });
        let loading = loading.collect();
        let search = cx.new(|cx| InputState::new(window, cx));
        settings::hint(&search, || tr!("Find a user or role"), window, cx);
        let typed = cx.subscribe(&search, |form, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                form.keep_grantee(cx);
                cx.notify();
            }
        });
        Self { source, places, shown: 0, grantee: None, search, _typed: typed, _loading: loading }
    }

    fn found(&self, cx: &App) -> Vec<Grantee> {
        let wanted = self.search.read(cx).value().trim().to_lowercase();
        let all = self.places[self.shown].grants().map_or(&[][..], |grants| &grants.grantees);
        all.iter().filter(|grantee| grantee.label().to_lowercase().contains(&wanted)).cloned().collect()
    }

    /// Selects the first one found, unless the selected one is still among them.
    fn keep_grantee(&mut self, cx: &mut Context<Self>) {
        let found = self.found(cx);
        if self.grantee.as_ref().is_none_or(|grantee| !found.contains(grantee)) {
            self.grantee = found.first().cloned();
        }
    }

    fn on_key(&mut self, key: &Key, _: &mut Window, cx: &mut Context<Self>) {
        let found = self.found(cx);
        let now = found.iter().position(|grantee| Some(grantee) == self.grantee.as_ref()).unwrap_or(0);
        self.grantee = found.get(key.step(now, found.len())).cloned();
        cx.notify();
    }

    fn wish(&mut self, privilege: &str, right: Right, cx: &mut Context<Self>) {
        let Some(grantee) = self.grantee.clone() else { return };
        let place = &mut self.places[self.shown];
        let now = place.grants().map(|grants| grants.right(&grantee, privilege)).unwrap_or_default();
        let key = (grantee, privilege.to_owned());
        if now == right {
            place.wishes.remove(&key);
        } else {
            place.wishes.insert(key, right);
        }
        cx.notify();
    }

    fn wish_all(&mut self, on: bool, cx: &mut Context<Self>) {
        let (Some(grantee), Some(grants)) = (&self.grantee, self.places[self.shown].grants()) else { return };
        let names = grants.privileges.iter().filter(|name| !on || *name != GRANT_OPTION);
        let wanted = names.map(|name| {
            let now = self.places[self.shown].right(grantee, name);
            // Without what is denied, they could do more than before.
            (name.clone(), if on { now.max(Right::Yes) } else { now.min(Right::No) })
        });
        for (name, right) in wanted.collect::<Vec<_>>() {
            self.wish(&name, right, cx);
        }
    }

    fn list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let place = &self.places[self.shown];
        let rows = self.found(cx).into_iter().enumerate().map(|(index, grantee)| {
            let label = SharedString::from(grantee.label());
            let is_changed = place.wishes.keys().any(|(changed, _)| *changed == grantee);
            let color = match place.grants().is_some_and(|grants| grants.has_any(&grantee)) {
                _ if is_changed => colors.accent,
                true => colors.text,
                false => colors.text_muted,
            };
            let selected = self.grantee.as_ref() == Some(&grantee);
            search_row(index, label.clone(), selected, cx)
                .on_click(cx.listener(move |form, _, _, cx| {
                    form.grantee = Some(grantee.clone());
                    cx.notify();
                }))
                .child(div().min_w_0().truncate().text_color(color).child(label))
        });
        v_flex().id("grantees").flex_1().min_h_0().overflow_y_scroll().children(rows.collect::<Vec<_>>())
    }

    fn rights(&self, grantee: &Grantee, grants: &Grants, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let (place, is_fixed) = (&self.places[self.shown], self.source.read_only);
        let rows = grants.privileges.iter().enumerate().map(|(index, name)| {
            let right = place.right(grantee, name);
            let (give, pass_on, deny) = (name.clone(), name.clone(), name.clone());
            let held = Checkbox::new(("right", index))
                .label(name.clone())
                .checked(right >= Right::Yes)
                .indeterminate(right == Right::Partly)
                .disabled(is_fixed)
                .on_change(cx.listener(move |form, on: &bool, _, cx| {
                    form.wish(&give, if *on { Right::Yes } else { Right::No }, cx);
                }));
            let option = Checkbox::new(("option", index))
                .label(tr!("May give it to others"))
                .accessibility_label(tr!("May give {right} to others", right = name))
                .checked(right == Right::WithGrant)
                .disabled(is_fixed || *grantee == Grantee::Everyone)
                .on_change(cx.listener(move |form, on: &bool, _, cx| {
                    form.wish(&pass_on, if *on { Right::WithGrant } else { Right::Yes }, cx);
                }));
            let denied = Checkbox::new(("denied", index))
                .label(tr!("Denied"))
                .accessibility_label(tr!("Deny {right}", right = name))
                .checked(right == Right::Denied)
                .disabled(is_fixed)
                .on_change(cx.listener(move |form, on: &bool, _, cx| {
                    form.wish(&deny, if *on { Right::Denied } else { Right::No }, cx);
                }));
            let reasons = grants.through(grantee, name).filter_map(reason).collect::<Vec<_>>();
            let reasons = (!reasons.is_empty()).then(|| {
                let reasons = SharedString::from(reasons.join(", "));
                let text = small_text(reasons.clone(), colors.text_muted).truncate();
                let tooltip = move |window: &mut Window, cx: &mut App| Tooltip::new(reasons.clone()).build(window, cx);
                div().id(("reasons", index)).flex_1().min_w_0().child(text).tooltip(tooltip)
            });
            h_flex()
                .h(dp(28.))
                .flex_none()
                .gap(dp(12.))
                .child(div().w(dp(190.)).flex_none().child(held))
                .when(Grants::can_pass_on(self.source.engine), |row| row.child(option))
                .when(Grants::can_deny(self.source.engine), |row| row.child(denied))
                .children(reasons)
        });
        v_flex().id("rights").flex_1().min_h_0().overflow_y_scroll().children(rows.collect::<Vec<_>>())
    }
}

/// `None` for what is said once for all rights.
fn reason(through: &Through) -> Option<String> {
    Some(match through {
        Through::Superuser => return None,
        Through::Everyone => tr!("Everyone has it").into(),
        Through::Role(role) => tr!("Also through {role}", role),
        Through::GivenBy(role) => tr!("Given by {role}", role),
        Through::Server => tr!("Also on the whole server").into(),
        Through::Database => tr!("Also on the whole database").into(),
        Through::Schema(schema) => tr!("Also on the schema {schema}", schema),
        Through::Columns => tr!("Only for some columns").into(),
        Through::Denied(why) => match &**why {
            Through::Everyone => tr!("Denied to everyone").into(),
            Through::Role(role) => tr!("Denied through {role}", role),
            Through::GivenBy(role) => tr!("Denied by {role}", role),
            Through::Database => tr!("Denied on the whole database").into(),
            Through::Schema(schema) => tr!("Denied on the schema {schema}", schema),
            Through::Columns => tr!("Denied for some columns").into(),
            Through::Superuser | Through::Server | Through::Denied(_) => tr!("Denied").into(),
        },
    })
}

impl ChangeForm for GrantsForm {
    fn statements(&self, _: &App) -> Result<Vec<String>, SharedString> {
        if self.source.read_only {
            return Err(tr!("{name} is read-only", name = self.source.title()).into());
        }
        let engine = self.source.engine;
        let statements = self.places.iter().filter_map(|place| Some(place.grants()?.statements(engine, &place.wishes)));
        let statements: Vec<String> = statements.flatten().collect();
        if statements.is_empty() { Err(tr!("Nothing has changed yet").into()) } else { Ok(statements) }
    }

    fn has_work(&self, cx: &App) -> bool {
        self.statements(cx).is_ok()
    }

    fn first_field(&self, cx: &App) -> Option<FocusHandle> {
        Some(self.search.focus_handle(cx))
    }
}

impl Render for GrantsForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let form = cx.entity();
        let places = (self.places.len() > 1).then(|| {
            let labels = [tr!("The schema itself"), tr!("All its tables and views")];
            let shown = choice(
                tr!("Permissions on"),
                0..self.places.len(),
                self.shown,
                move |place| labels[place].into(),
                move |place, _, cx| {
                    form.update(cx, |form, cx| {
                        form.shown = place;
                        form.keep_grantee(cx);
                        cx.notify();
                    });
                },
            );
            h_flex().gap(dp(12.)).child(spoken(tr!("Permissions on"))).child(shown)
        });
        let search = div()
            .key_context(search_list::CONTEXT)
            .on_action(cx.listener(Self::on_key))
            .child(text_field(&self.search).aria_label(tr!("Find a user or role")));
        let left = v_flex().w(dp(230.)).h_full().flex_none().gap(dp(6.)).child(search).child(self.list(cx));

        let right = match (&self.places[self.shown].grants, &self.grantee) {
            (None, _) => h_flex().size_full().justify_center().child(spinner(cx)).into_any_element(),
            (Some(Err(error)), _) => icon_label(IconName::CircleAlert, error.clone(), colors.danger).into_any_element(),
            (Some(Ok(_)), None) => small_text(tr!("Nothing found"), colors.text_muted).into_any_element(),
            (Some(Ok(grants)), Some(grantee)) => {
                let is_owner = matches!(grantee, Grantee::Role(name) if grants.owners.contains(name));
                let note = match () {
                    () if grants.through(grantee, "").any(|through| *through == Through::Superuser) => {
                        Some(tr!("Superusers have all rights"))
                    }
                    () if is_owner => Some(tr!("Owner")),
                    () => None,
                };
                let all = text_button("all", tr!("All"), colors.accent)
                    .on_click(cx.listener(|form, _, _, cx| form.wish_all(true, cx)));
                let none = text_button("none", tr!("None"), colors.accent)
                    .on_click(cx.listener(|form, _, _, cx| form.wish_all(false, cx)));
                let head = h_flex()
                    .gap(dp(12.))
                    .child(spoken(grantee.label()))
                    .children(note.map(|note| small_text(note, colors.text_muted)))
                    .child(div().flex_1())
                    .when(!self.source.read_only, |head| head.child(all).child(none));
                v_flex().size_full().gap(dp(8.)).child(head).child(self.rights(grantee, grants, cx)).into_any_element()
            }
        };
        let right = div().flex_1().min_w_0().h_full().child(right);
        v_flex()
            .gap(dp(10.))
            .children(places)
            .child(h_flex().items_stretch().h(dp(320.)).gap(dp(16.)).child(left).child(right))
    }
}
