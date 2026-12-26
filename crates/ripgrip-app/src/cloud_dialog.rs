//! Finds the databases of an AWS account, and adds those that the user picks.

use std::{collections::BTreeSet, rc::Rc};

use gpui_kit::{
    App, Context, Entity, Focusable as _, SharedString, Task, Window,
    assets::IconName,
    component::{
        Disableable as _, WindowExt as _,
        button::Button,
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputState},
        menu::PopupMenuItem,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
};
use ripgrip_db::{
    DataSource, Engine,
    cloud::{CloudDatabase, Found},
};

use crate::{
    language::{self, counted, tr},
    source_dialog::row,
    theme::{SMALL_TEXT, dp, palette},
    widgets::{
        dialog_button, dialog_footer, error_bar, icon_button, long_menu, opens_menu, plain, small_text, spinner, spoken,
    },
    workspace::Workspace,
};

type OnAdd = Rc<dyn Fn(Vec<DataSource>, &mut App)>;

pub struct CloudDialog {
    workspace: Entity<Workspace>,
    /// Logs in. If the user came from one with an access key, that is the login.
    account: DataSource,
    /// Those of this computer.
    profiles: Vec<String>,
    profile: Entity<InputState>,
    regions: Entity<InputState>,
    /// What was asked for last, with the answer.
    asked: Option<(String, String)>,
    answer: Option<Result<Found, SharedString>>,
    chosen: BTreeSet<usize>,
    _reading: Task<()>,
    _finding: Option<Task<()>>,
}

impl CloudDialog {
    /// `account` is a data source for DynamoDB. `on_add` gets what the user picks.
    pub fn open(
        account: DataSource,
        workspace: &Entity<Workspace>,
        on_add: impl Fn(Vec<DataSource>, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let on_add: OnAdd = Rc::new(on_add);
        let dialog = cx.new(|cx| Self::new(account, workspace, window, cx));
        let state = dialog.read(cx);
        let first = if state.account.user.is_empty() { &state.profile } else { &state.regions };
        let focus = first.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        window.open_dialog(cx, move |window_dialog, _, cx| {
            let (enter, click) = ((dialog.clone(), on_add.clone()), (dialog.clone(), on_add.clone()));
            let has_chosen = !dialog.read(cx).chosen.is_empty();
            plain(window_dialog, dp(860.), cx)
                .title(tr!("Find in AWS Account"))
                .child(dialog.clone())
                .on_ok(move |_, window, cx| {
                    // Enter in a field asks again. It would be a surprise if it added something.
                    let (dialog, on_add) = &enter;
                    if dialog.read(cx).is_typed(cx) {
                        dialog.update(cx, |dialog, cx| dialog.find(window, cx));
                        return false;
                    }
                    Self::add(dialog, on_add, cx)
                })
                .footer(dialog_footer(tr!("Add"), has_chosen, move |window, cx| {
                    if Self::add(&click.0, &click.1, cx) {
                        window.close_dialog(cx);
                    }
                }))
        });
    }

    fn new(account: DataSource, workspace: &Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let profile = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr!("One of ~/.aws/config, or the default if empty"))
                .default_value(account.aws_profile.clone())
        });
        let regions = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr!("eu-west-1, us-east-1, or that of the profile if empty"))
                .default_value(account.database.clone())
        });
        let reading = if cfg!(test) {
            // The profiles of the developer are none of the business of a test.
            Task::ready(())
        } else {
            let job = workspace.read(cx).backend.aws_profiles();
            cx.spawn(async move |dialog, cx| {
                let Ok(profiles) = job.await else { return };
                let _ = dialog.update(cx, |dialog: &mut Self, cx| {
                    dialog.profiles = profiles;
                    cx.notify();
                });
            })
        };
        Self {
            workspace: workspace.clone(),
            account,
            profiles: Vec::new(),
            profile,
            regions,
            asked: None,
            answer: None,
            chosen: BTreeSet::new(),
            _reading: reading,
            _finding: None,
        }
    }

    fn typed(&self, cx: &App) -> (String, String) {
        (self.profile.read(cx).value().trim().to_owned(), self.regions.read(cx).value().trim().to_owned())
    }

    /// The fields say something else than the list below.
    fn is_typed(&self, cx: &App) -> bool {
        self.asked.as_ref() != Some(&self.typed(cx))
    }

    fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.typed(cx);
        let is_between = |c: char| c == ',' || c.is_whitespace();
        let mut regions = Vec::new();
        for region in typed.1.split(is_between).filter(|region| !region.is_empty()).map(str::to_lowercase) {
            if !regions.contains(&region) {
                regions.push(region);
            }
        }
        let account = DataSource { aws_profile: typed.0.clone(), ..self.account.clone() };
        let job = self.workspace.read(cx).backend.find_in_cloud(&account, regions);
        self.asked = Some(typed);
        self.answer = None;
        self.chosen.clear();
        self._finding = Some(cx.spawn_in(window, async move |dialog, cx| {
            let Ok(answer) = job.await else { return };
            let _ = dialog.update(cx, |dialog, cx| {
                dialog.answer = Some(answer.map_err(|error| language::message(&error.message).into_owned().into()));
                dialog._finding = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn found(&self) -> &[CloudDatabase] {
        self.answer.as_ref().and_then(|answer| answer.as_ref().ok()).map_or(&[], |found| &found.databases)
    }

    /// Whether a click closes the dialog, as there is something to add.
    fn add(dialog: &Entity<Self>, on_add: &OnAdd, cx: &mut App) -> bool {
        let state = dialog.read(cx);
        let chosen = state.chosen.iter().filter_map(|index| state.found().get(*index));
        let sources: Vec<_> = chosen.map(|found| found.source.clone()).collect();
        if sources.is_empty() {
            return false;
        }
        on_add(sources, cx);
        true
    }

    fn is_known(&self, found: &DataSource, cx: &App) -> bool {
        let is_same = |known: &DataSource| {
            known.engine == found.engine
                && known.host.eq_ignore_ascii_case(&found.host)
                && match found.engine {
                    Engine::DynamoDb => known.aws_profile == found.aws_profile && known.database == found.database,
                    _ => known.port == found.port,
                }
        };
        self.workspace.read(cx).sources().iter().any(is_same)
    }

    fn fields(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_finding = self._finding.is_some();
        let find = Button::new("find").label(tr!("Find")).disabled(is_finding);
        let dialog = cx.entity();
        let find = dialog_button(find, move |window, cx| dialog.update(cx, |dialog, cx| dialog.find(window, cx)));
        let regions = Input::new(&self.regions).aria_label(tr!("Regions"));
        let regions = h_flex().gap(dp(8.)).child(div().flex_1().min_w_0().child(regions)).child(find);

        let login = if self.account.user.is_empty() {
            let field = Input::new(&self.profile).aria_label(tr!("AWS profile"));
            let field = h_flex().gap(dp(8.)).child(div().flex_1().min_w_0().child(field));
            let field = field.when(!self.profiles.is_empty(), |field| field.child(self.profile_menu(cx)));
            row(tr!("AWS profile"), field)
        } else {
            row(tr!("Access key ID"), spoken(self.account.user.clone()))
        };
        v_flex().gap(dp(8.)).child(login).child(row(tr!("Regions"), regions))
    }

    fn profile_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (profiles, field) = (self.profiles.clone(), self.profile.clone());
        opens_menu(icon_button(IconName::ChevronDown, tr!("Choose a Profile"), true, cx), move |menu, _, cx| {
            profiles.iter().fold(long_menu(menu, profiles.len(), cx), |menu, name| {
                let (field, chosen) = (field.clone(), name.clone());
                menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, window, cx| {
                    field.update(cx, |field, cx| field.set_value(chosen.clone(), window, cx));
                }))
            })
        })
    }

    fn list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let rows = self.found().iter().enumerate().map(|(index, found)| {
            let is_known = self.is_known(&found.source, cx);
            let source = &found.source;
            let place = if source.engine == Engine::DynamoDb { String::new() } else { source.host.clone() };
            let place = if is_known { tr!("Already here").to_owned() } else { place };
            let choose = cx.listener(move |dialog, on: &bool, _, cx| {
                match *on {
                    true => dialog.chosen.insert(index),
                    false => dialog.chosen.remove(&index),
                };
                cx.notify();
            });
            let check = Checkbox::new(("found", index))
                .label(source.name.clone())
                .checked(self.chosen.contains(&index))
                .disabled(is_known)
                .on_change(choose);
            let part = |text: String| small_text(text, colors.text_muted).truncate();
            h_flex()
                .h(dp(26.))
                .gap(dp(12.))
                .child(div().w(dp(210.)).flex_none().min_w_0().overflow_hidden().child(check))
                .child(part(found.about.clone()).w(dp(150.)).flex_none())
                .child(part(found.region.clone()).w(dp(96.)).flex_none())
                .child(part(place).flex_1().min_w_0())
        });
        v_flex().id("found").max_h(dp(300.)).overflow_y_scroll().children(rows.collect::<Vec<_>>())
    }

    /// Takes all that are not here yet, or none.
    fn all(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let new = self.found().iter().enumerate().filter(|(_, found)| !self.is_known(&found.source, cx));
        let new: BTreeSet<_> = new.map(|(index, _)| index).collect();
        let is_all = !new.is_empty() && self.chosen == new;
        Checkbox::new("all")
            .label(tr!("{databases} found", databases = counted(self.found().len(), "database")))
            .checked(is_all)
            .disabled(new.is_empty())
            .on_change(cx.listener(move |dialog, on: &bool, _, cx| {
                dialog.chosen = if *on { new.clone() } else { BTreeSet::new() };
                cx.notify();
            }))
    }
}

impl Render for CloudDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let body = v_flex().gap(dp(12.)).child(self.fields(cx));
        let found = match &self.answer {
            _ if self._finding.is_some() => {
                let waiting = small_text(tr!("Asking AWS…"), colors.text_muted);
                return body.child(h_flex().gap(dp(8.)).child(spinner(cx)).child(waiting));
            }
            None => {
                let hint = tr!("Lists the databases of RDS, Aurora, ElastiCache and DynamoDB. Nothing is changed.");
                return body.child(spoken(hint).text_color(colors.text_muted));
            }
            Some(Err(error)) => return body.child(error_bar(error.clone(), cx)),
            Some(Ok(found)) => found,
        };
        let problems = found.problems.iter().map(|problem| {
            let reason = language::message(&problem.message);
            let text = format!("{} ({}): {reason}", problem.services, problem.region);
            spoken(text).text_size(SMALL_TEXT).text_color(colors.danger)
        });
        let problems: Vec<_> = problems.collect();
        let has_problems = !problems.is_empty();
        let nothing = small_text(tr!("There are no databases"), colors.text_muted);
        body.map(|body| match found.databases.is_empty() {
            true => body.when(!has_problems, |body| body.child(nothing)),
            false => body.child(self.all(cx)).child(self.list(cx)),
        })
        .when(has_problems, |body| {
            body.child(v_flex().id("problems").max_h(dp(120.)).overflow_y_scroll().gap(dp(4.)).children(problems))
        })
    }
}
