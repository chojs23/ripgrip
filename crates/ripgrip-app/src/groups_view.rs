//! The groups of a Redis stream: who reads it together, and which entries are not done yet.

use gpui_kit::{
    App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable as _, Role, SharedString, Subscription,
    Window,
    assets::IconName,
    component::{
        h_flex,
        input::{Input, InputEvent, InputState},
        resizable::{resizable_panel, v_resizable},
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    px,
};
use ripgrip_db::{
    DataSource, ResultSet, Value,
    stream_groups::{self, Start, StreamGroups},
};

use crate::{
    action::Action,
    backend::{Command, Event, SessionHandle},
    change_dialog::{ChangeDialog, ChangeForm, Look},
    data_view::{DataEvent, DataView},
    grid::GridModel as _,
    journal::Journal,
    key_dialogs::place,
    language::{counted, tr},
    source_dialog::row,
    table_data::{Arrangement, TableData, next_sort},
    theme::{dp, palette},
    widgets::{choice, error_bar, icon_button, small_text, spinner, spoken, tab, toolbar, toolbar_separator},
    workspace::Workspace,
};

pub struct GroupsView {
    source: DataSource,
    workspace: Entity<Workspace>,
    session: SessionHandle,
    pub key: Vec<u8>,
    /// The group that the lower lists are about.
    group: Option<Vec<u8>>,
    groups: Entity<DataView>,
    pending: Entity<DataView>,
    consumers: Entity<DataView>,
    shows_consumers: bool,
    /// Not all of the pending entries are in the list.
    has_more: bool,
    busy: bool,
    /// Something was asked for while the session was busy.
    again: bool,
    error: Option<String>,
    _subscriptions: [Subscription; 7],
}

impl EventEmitter<Action> for GroupsView {}

impl GroupsView {
    pub fn new(
        key: Vec<u8>,
        journal: Entity<Journal>,
        source: &DataSource,
        workspace: &Entity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let backend = workspace.read(cx).backend.clone();
        let [groups, pending, consumers] =
            [(); 3].map(|()| cx.new(|cx| DataView::new(TableData::default(), window, cx)));
        let on_event = |_: &mut Self, view: Entity<DataView>, event: &DataEvent, cx: &mut Context<Self>| match event {
            &DataEvent::Sort { column } => {
                view.update(cx, |data, cx| data.arrange(cx, move |rows| next_sort(rows, column)));
            }
            DataEvent::Tell(status) => cx.emit(Action::Status(status.clone())),
            // Nothing else can be done with these rows.
            _ => {}
        };
        let grid = groups.read(cx).grid.clone();
        let _subscriptions = [
            cx.subscribe(&groups, on_event),
            cx.subscribe(&pending, on_event),
            cx.subscribe(&consumers, on_event),
            cx.observe(&grid, |view, _, cx| view.follow(cx)),
            // The buttons depend on what is selected.
            cx.observe(&groups, |_, _, cx| cx.notify()),
            cx.observe(&pending, |_, _, cx| cx.notify()),
            cx.observe(&consumers, |_, _, cx| cx.notify()),
        ];
        let mut view = Self {
            source: source.clone(),
            workspace: workspace.clone(),
            session: backend.session_in(journal, source, window, cx, Self::on_event),
            key,
            group: None,
            groups,
            pending,
            consumers,
            shows_consumers: false,
            has_more: false,
            busy: false,
            again: false,
            error: None,
            _subscriptions,
        };
        view.reload(cx);
        view
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.busy {
            self.again = true;
            return;
        }
        (self.busy, self.error) = (true, None);
        self.session.send(Command::ReadGroups { key: self.key.clone(), group: self.group.clone() });
    }

    /// Shows what is in the selected group.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let view = self.groups.read(cx);
        let Some((row, _)) = view.grid.read(cx).current(cx) else { return };
        let name = view.data(cx).value(row, 0).clone().into_bytes();
        if self.group.as_ref() != Some(&name) {
            self.group = Some(name);
            self.reload(cx);
        }
    }

    fn on_event(&mut self, event: Event, _: &mut Window, cx: &mut Context<Self>) {
        let Event::Groups(result) = event else { return };
        self.busy = false;
        if std::mem::take(&mut self.again) {
            return self.reload(cx);
        }
        match result {
            Ok(StreamGroups { groups, group, consumers, pending }) => {
                self.group = group;
                self.has_more = pending.has_more;
                // The number of rows would count on as if there were another page.
                let pending = ResultSet { has_more: false, ..pending };
                for (view, rows) in [(&self.groups, groups), (&self.consumers, consumers), (&self.pending, pending)] {
                    view.update(cx, |view, cx| {
                        let same = view.data(cx).result.columns == rows.columns;
                        let arrangement =
                            if same { view.data(cx).arrangement().clone() } else { Arrangement::default() };
                        view.replace(TableData::of_query(rows, arrangement), true, cx);
                    });
                }
            }
            Err(error) => {
                if let Some(secret) = error.missing_secret() {
                    cx.emit(Action::AskPassword(self.source.id, secret));
                }
                self.error = Some(error.message);
            }
        }
        cx.notify();
    }

    fn group_name(&self) -> String {
        self.group.as_deref().map(|name| String::from_utf8_lossy(name).into_owned()).unwrap_or_default()
    }

    /// The first cells of the selected rows.
    fn selected(&self, view: &Entity<DataView>, cx: &App) -> Vec<Value> {
        let view = view.read(cx);
        let rows = view.grid.read(cx).selected_rows(cx).into_iter().flatten();
        rows.map(|row| view.data(cx).value(row, 0).clone()).collect()
    }

    // ------------------------------------------------------------------------
    // Changes
    // ------------------------------------------------------------------------

    /// Shows the commands of a form, and runs them if the user agrees.
    fn change<F: ChangeForm>(
        &self,
        title: String,
        button: &'static str,
        done: String,
        form: Entity<F>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let look = Look { title, button, width: dp(560.), preview_height: dp(84.) };
        let view = cx.weak_entity();
        let on_done = move |_: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |view, cx| {
                cx.emit(Action::info(done.clone()));
                view.reload(cx);
            });
        };
        ChangeDialog::open(look, form, self.source.clone(), &self.workspace, on_done, window, cx);
    }

    /// Makes a group, or lets the one that is shown go on from somewhere else.
    fn edit_group(&mut self, is_new: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (name, place) = (self.group_name(), place(&self.source));
        let (title, button, done) = match is_new {
            true => (tr!("New Group in {place}", place), tr!("Create"), tr!("Group created").to_owned()),
            false => (tr!("Move Group {name} in {place}", name, place), tr!("Move"), tr!("Group {name} moved", name)),
        };
        let old = self.group.clone().filter(|_| !is_new);
        let form = cx.new(|cx| GroupForm::new(self.key.clone(), old, window, cx));
        self.change(title, button, done, form, window, cx);
    }

    fn delete_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = &self.group else { return };
        let commands = vec![stream_groups::delete(&self.key, group)];
        let effect = tr!(
            "The entries stay in the stream. But nobody knows any more which of them this group has read, and which are pending."
        );
        let (name, place) = (self.group_name(), place(&self.source));
        let (title, done) = (tr!("Delete Group {name} in {place}", name, place), tr!("Group {name} deleted", name));
        self.change(title, tr!("Delete"), done, cx.new(|_| Confirm { commands, effect }), window, cx);
    }

    fn delete_consumers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let names: Vec<Vec<u8>> = self.selected(&self.consumers, cx).into_iter().map(Value::into_bytes).collect();
        let Some(group) = self.group.as_ref().filter(|_| !names.is_empty()) else { return };
        let commands = stream_groups::delete_consumers(&self.key, group, &names);
        let effect = tr!(
            "What is still pending for a deleted consumer is lost for the group. Give these entries to another consumer first."
        );
        let (what, place) = (counted(names.len(), "consumer"), place(&self.source));
        let (title, done) = (tr!("Delete Consumers in {place}", place), tr!("{what} deleted", what));
        self.change(title, tr!("Delete"), done, cx.new(|_| Confirm { commands, effect }), window, cx);
    }

    fn ids(&self, cx: &App) -> Vec<String> {
        self.selected(&self.pending, cx).iter().filter_map(Value::display).collect()
    }

    fn acknowledge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.ids(cx);
        let Some(group) = self.group.as_ref().filter(|_| !ids.is_empty()) else { return };
        let commands = stream_groups::acknowledge(&self.key, group, &ids);
        let effect = tr!("The group counts these entries as done, and no consumer gets them again.");
        let (what, place) = (entries(ids.len() as u64), place(&self.source));
        let (title, done) = (tr!("Acknowledge Entries in {place}", place), tr!("{what} acknowledged", what));
        self.change(title, tr!("Acknowledge"), done, cx.new(|_| Confirm { commands, effect }), window, cx);
    }

    fn claim(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.ids(cx);
        let Some(group) = self.group.clone().filter(|_| !ids.is_empty()) else { return };
        let (what, place) = (entries(ids.len() as u64), place(&self.source));
        let (title, done) = (tr!("Hand Over Entries in {place}", place), tr!("{what} handed over", what));
        let key = self.key.clone();
        let form = cx.new(|cx| {
            let consumer = cx.new(|cx| InputState::new(window, cx));
            let typed = notify_when_typed(&consumer, cx);
            ClaimForm { key, group, ids, consumer, _typed: typed }
        });
        self.change(title, tr!("Hand Over"), done, form, window, cx);
    }
}

/// "1 entry", "2 entries".
pub fn entries(count: u64) -> String {
    match count {
        1 => tr!("1 entry").into(),
        _ => tr!("{count} entries", count),
    }
}

impl Render for GroupsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let can_change = !self.source.read_only;
        let has_group = self.group.is_some();
        type Press = fn(&mut GroupsView, &mut Window, &mut Context<GroupsView>);
        let button = |icon, label: &'static str, enabled, press: Press, cx: &mut Context<Self>| {
            let on_click = cx.listener(move |view, _: &ClickEvent, window, cx| press(view, window, cx));
            icon_button(icon, label, enabled, cx).on_click(on_click)
        };
        let reload = button(IconName::RefreshCw, tr!("Reload Groups"), !self.busy, |view, _, cx| view.reload(cx), cx);
        let top = toolbar(cx)
            .child(reload)
            .when(can_change, |bar| {
                let new: Press = |view, window, cx| view.edit_group(true, window, cx);
                let moved: Press = |view, window, cx| view.edit_group(false, window, cx);
                bar.child(toolbar_separator(cx))
                    .child(button(IconName::Plus, tr!("New Group…"), true, new, cx))
                    .child(button(IconName::Milestone, tr!("Move Group…"), has_group, moved, cx))
                    .child(button(IconName::Trash, tr!("Delete Group…"), has_group, Self::delete_group, cx))
            })
            .when(self.busy, |bar| bar.child(spinner(cx)));

        let lists = [(false, tr!("Pending Entries"), IconName::Hourglass), (true, tr!("Consumers"), IconName::Users)];
        let tabs = lists.map(|(consumers, label, icon)| {
            let selected = self.shows_consumers == consumers;
            let tint = if selected { colors.accent } else { colors.text_muted };
            tab(label.into(), icon, tint, label.into(), selected, cx).on_click(cx.listener(move |view, _, _, cx| {
                view.shows_consumers = consumers;
                cx.notify();
            }))
        });
        let tabs = h_flex().id("group-lists").role(Role::TabList).gap(dp(4.)).children(tabs);
        let shown = if self.shows_consumers { &self.consumers } else { &self.pending };
        let selected = shown.read(cx).grid.read(cx).current(cx).is_some();
        let more = (self.has_more && !self.shows_consumers).then(|| {
            let count = self.pending.read(cx).data(cx).result.rows.len();
            small_text(tr!("Only the oldest {count}", count), colors.text_muted)
        });
        let below = toolbar(cx)
            .child(tabs)
            .child(div().flex_1())
            .children(more)
            .when(can_change && !self.shows_consumers, |bar| {
                bar.child(button(IconName::Check, tr!("Acknowledge…"), selected, Self::acknowledge, cx)).child(button(
                    IconName::UserRoundPlus,
                    tr!("Hand Over to Another Consumer…"),
                    selected,
                    Self::claim,
                    cx,
                ))
            })
            .when(can_change && self.shows_consumers, |bar| {
                bar.child(button(IconName::Trash, tr!("Delete Consumers…"), selected, Self::delete_consumers, cx))
            });

        let is_empty = !self.busy && self.error.is_none() && !has_group;
        let content = match is_empty {
            true => {
                let hint = small_text(tr!("This stream has no groups"), colors.text_faint);
                h_flex().size_full().justify_center().child(hint).into_any_element()
            }
            false => {
                let below = v_flex().size_full().child(below).child(div().flex_1().min_h_0().child(shown.clone()));
                v_resizable("groups-split")
                    .child(resizable_panel().size(px(160.)).size_range(px(80.)..px(2000.)).child(self.groups.clone()))
                    .child(resizable_panel().size_range(px(100.)..px(4000.)).child(below))
                    .into_any_element()
            }
        };
        v_flex()
            .size_full()
            .child(top)
            .children(self.error.clone().map(|error| error_bar(error, cx)))
            .child(div().flex_1().min_h_0().w_full().child(content))
    }
}

// ----------------------------------------------------------------------------
// Forms
// ----------------------------------------------------------------------------

/// Commands without anything to fill in, and what they do.
struct Confirm {
    commands: Vec<String>,
    effect: &'static str,
}

impl ChangeForm for Confirm {
    fn statements(&self, _: &App) -> Result<Vec<String>, SharedString> {
        Ok(self.commands.clone())
    }
}

impl Render for Confirm {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        spoken(self.effect).whitespace_normal()
    }
}

struct GroupForm {
    key: Vec<u8>,
    /// `None` makes a new one.
    old: Option<Vec<u8>>,
    name: Entity<InputState>,
    from: Reads,
    id: Entity<InputState>,
    _typed: [Subscription; 2],
}

/// Where a group starts.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reads {
    Now,
    First,
    Entry,
}

fn notify_when_typed<T: 'static>(field: &Entity<InputState>, cx: &mut Context<T>) -> Subscription {
    cx.subscribe(field, |_, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    })
}

impl GroupForm {
    fn new(key: Vec<u8>, old: Option<Vec<u8>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        let id = cx.new(|cx| InputState::new(window, cx).placeholder("1700000000000-0"));
        let _typed = [notify_when_typed(&name, cx), notify_when_typed(&id, cx)];
        Self { key, old, name, from: Reads::Now, id, _typed }
    }
}

impl ChangeForm for GroupForm {
    fn statements(&self, cx: &App) -> Result<Vec<String>, SharedString> {
        let id = self.id.read(cx).value().trim().to_owned();
        let start = match self.from {
            Reads::Now => Start::New,
            Reads::First => Start::All,
            Reads::Entry if id.is_empty() => return Err(tr!("Type the id of an entry").into()),
            Reads::Entry => Start::After(id),
        };
        if let Some(old) = &self.old {
            return Ok(vec![stream_groups::move_to(&self.key, old, &start)]);
        }
        let name = self.name.read(cx).value();
        if name.trim().is_empty() {
            return Err(tr!("Type a name for the group").into());
        }
        Ok(vec![stream_groups::create(&self.key, name.trim(), &start)])
    }

    fn first_field(&self, cx: &App) -> Option<FocusHandle> {
        self.old.is_none().then(|| self.name.focus_handle(cx))
    }
}

impl Render for GroupForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = cx.entity();
        let label = |from| match from {
            Reads::Now => tr!("Only new entries").into(),
            Reads::First => tr!("All entries").into(),
            Reads::Entry => tr!("Entries after an id").into(),
        };
        let choose = move |from, _: &mut Window, cx: &mut App| {
            form.update(cx, |form, cx| {
                form.from = from;
                cx.notify();
            });
        };
        let from = choice(tr!("Reads"), [Reads::Now, Reads::First, Reads::Entry], self.from, label, choose);
        let name = self.old.is_none().then(|| row(tr!("Name"), Input::new(&self.name).aria_label(tr!("Name"))));
        let id =
            (self.from == Reads::Entry).then(|| row(tr!("Entry id"), Input::new(&self.id).aria_label(tr!("Entry id"))));
        v_flex().gap(dp(10.)).children(name).child(row(tr!("Reads"), from)).children(id)
    }
}

struct ClaimForm {
    key: Vec<u8>,
    group: Vec<u8>,
    ids: Vec<String>,
    consumer: Entity<InputState>,
    _typed: Subscription,
}

impl ChangeForm for ClaimForm {
    fn statements(&self, cx: &App) -> Result<Vec<String>, SharedString> {
        let consumer = self.consumer.read(cx).value();
        if consumer.trim().is_empty() {
            return Err(tr!("Type the name of a consumer").into());
        }
        Ok(stream_groups::claim(&self.key, &self.group, consumer.trim(), &self.ids))
    }

    fn first_field(&self, cx: &App) -> Option<FocusHandle> {
        Some(self.consumer.focus_handle(cx))
    }
}

impl Render for ClaimForm {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        row(tr!("Consumer"), Input::new(&self.consumer).aria_label(tr!("Consumer")))
    }
}
