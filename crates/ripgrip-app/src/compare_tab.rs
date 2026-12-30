//! Compares the structure of two schemas, or of two objects in them, and writes the SQL that makes one like the other.

use std::{ops::Range, sync::Arc};

use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, Hsla, SharedString, Subscription,
    Task, UniformListScrollHandle, Window,
    assets::IconName,
    component::{
        Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        resizable::{resizable_panel, v_resizable},
        scroll::ScrollableElement as _,
        tooltip::Tooltip,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    px, uniform_list,
};
use ripgrip_db::{
    DataSource, DbObject, Engine,
    compare::{Change, Comparison, Difference},
};
use uuid::Uuid;

use crate::{
    action::{Action, Compared},
    editor::SqlEditor,
    language::{self, counted, tr},
    place::{ObjectPlace, ObjectType, Place, object_picker, place_picker},
    theme::{Palette, ROW_HEIGHT, dp, palette},
    widgets::{error_bar, icon_button, small_text, spinner, spoken, toolbar, toolbar_separator},
    workspace::Workspace,
};

pub struct CompareTab {
    /// The data source of what changes.
    pub source: DataSource,
    target: ObjectPlace,
    model: ObjectPlace,
    /// `None` for whole schemas.
    subject: Option<ObjectType>,
    workspace: Entity<Workspace>,
    /// What `comparison` is about, or will be once it is loaded: what changes, and its model.
    compared: Option<[Option<Side>; 2]>,
    comparison: Option<Arc<Comparison>>,
    chosen: Vec<bool>,
    lines: Vec<Line>,
    script: Entity<SqlEditor>,
    error: Option<String>,
    loading: Option<Task<()>>,
    /// Finds out how the SQL files change.
    writing: Option<Task<()>>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    _workspace_changed: Subscription,
}

/// The object is `None` for a whole schema.
type Side = (DataSource, String, Option<DbObject>);

/// One row of the list.
#[derive(Clone, Copy)]
enum Line {
    Difference(usize),
    /// The second number is the position in the difference.
    Detail(usize, usize),
    Problem(usize, usize),
}

impl EventEmitter<Action> for CompareTab {}

impl Focusable for CompareTab {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CompareTab {
    pub fn new(
        workspace: &Entity<Workspace>,
        source: DataSource,
        Compared { subject, target, model }: Compared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let script = cx.new(|cx| SqlEditor::viewer(source.id, source.engine, workspace, window, cx));
        cx.subscribe(&script, |_, _, action: &Action, cx| cx.emit(action.clone())).detach();
        let model = model.unwrap_or_else(|| {
            // Another object is often in the same schema. A server can have several schemas to compare too, but a file
            // only has this one.
            let place = match subject.is_some() {
                true => target.place.clone(),
                false => Place { source: (!source.engine.is_file()).then_some(source.id), schema: None },
            };
            ObjectPlace { place, name: None }
        });
        let mut tab = Self {
            target,
            model,
            subject,
            source,
            workspace: workspace.clone(),
            compared: None,
            comparison: None,
            chosen: Vec::new(),
            lines: Vec::new(),
            script,
            error: None,
            loading: None,
            writing: None,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            _workspace_changed: cx.observe_in(workspace, window, |tab, _, window, cx| tab.follow(window, cx)),
        };
        tab.follow(window, cx);
        tab
    }

    pub fn title(&self) -> String {
        let name = self.target.name.as_ref().or(self.target.place.schema.as_ref());
        tr!("{name} Compare", name = name.unwrap_or(&self.source.name))
    }

    pub fn is_about(&self, source: Uuid) -> bool {
        [&self.target, &self.model].iter().any(|side| side.place.source == Some(source))
    }

    fn choose(&mut self, target: ObjectPlace, model: ObjectPlace, window: &mut Window, cx: &mut Context<Self>) {
        (self.target, self.model) = (target, model);
        let ids: Vec<Uuid> = [&self.target, &self.model].into_iter().filter_map(|side| side.place.source).collect();
        self.workspace.update(cx, |workspace, cx| ids.into_iter().for_each(|id| workspace.ensure_loaded(id, cx)));
        self.follow(window, cx);
    }

    fn places_now(&self, workspace: &Workspace) -> [Option<Side>; 2] {
        [&self.target, &self.model].map(|side| {
            let (source, schema) = side.place.resolve(workspace)?;
            let object = match self.subject {
                Some(subject) => Some(side.object(subject, workspace)?),
                None => None,
            };
            Some((source, schema, object))
        })
    }

    /// Compares as soon as both sides are known.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace.read(cx);
        let (target, model) = (self.target.clone(), self.model.clone());
        if let Some(subject) = self.subject {
            self.target.settle(&model, subject, workspace);
            self.model.settle(&target, subject, workspace);
        } else {
            self.target.place.settle(&model.place, workspace);
            self.model.place.settle(&target.place, workspace);
        }
        if let Some(source) =
            self.target.place.source.and_then(|id| workspace.source(id)).filter(|s| **s != self.source)
        {
            self.source = source.clone();
            self.script.update(cx, |script, cx| script.set_source(&self.source, cx));
        }
        let places = self.places_now(self.workspace.read(cx));
        if self.compared.as_ref() != Some(&places) {
            // Its SQL would run in the wrong schema.
            self.show(None, window, cx);
            self.load(window, cx);
        }
        cx.notify();
    }

    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace.read(cx);
        let places = self.places_now(workspace);
        self.compared = Some(places.clone());
        self.error = None;
        let [Some((target, to, changed)), Some((model, from, wanted))] = places else {
            self.loading = None;
            return self.show(None, window, cx);
        };
        let jobs = [workspace.backend.structure(&model, &from), workspace.backend.structure(&target, &to)];
        self.loading = Some(cx.spawn_in(window, async move |tab, cx| {
            let mut structures = Vec::new();
            for (job, source) in jobs.into_iter().zip([model, target]) {
                let Ok(result) = job.await else { return };
                match result {
                    Ok(structure) => structures.push(structure),
                    Err(error) => {
                        let _ = tab.update_in(cx, |tab, window, cx| {
                            if let Some(question) = Action::question(source.id, &error) {
                                cx.emit(question);
                            }
                            tab.error = Some(format!("{}: {}", source.title(), error.message));
                            tab.loading = None;
                            tab.show(None, window, cx);
                        });
                        return;
                    }
                }
            }
            let [model, target] = structures.try_into().expect("there is one for each job");
            let comparison = cx.background_spawn(async move {
                match (wanted, changed) {
                    (Some(wanted), Some(changed)) => Comparison::of_objects(model, &wanted, target, &changed),
                    _ => Ok(Comparison::new(model, target)),
                }
            });
            let comparison = comparison.await;
            let _ = tab.update_in(cx, |tab, window, cx| {
                tab.loading = None;
                tab.error = comparison.as_ref().err().map(|error| language::message(&error.message).into_owned());
                tab.show(comparison.ok(), window, cx);
            });
        }));
        cx.notify();
    }

    fn show(&mut self, comparison: Option<Comparison>, window: &mut Window, cx: &mut Context<Self>) {
        let differences = comparison.iter().flat_map(|comparison| &comparison.differences);
        // What deletes rows or columns is for the user to choose.
        self.chosen = differences.clone().map(|found| !found.loses_data()).collect();
        let lines = differences.enumerate().flat_map(|(index, found)| {
            let details = (0..found.details.len()).map(move |detail| Line::Detail(index, detail));
            let problems = (0..found.problems.len()).map(move |problem| Line::Problem(index, problem));
            [Line::Difference(index)].into_iter().chain(details).chain(problems)
        });
        self.lines = lines.collect();
        self.comparison = comparison.map(Arc::new);
        self.write_script(window, cx);
    }

    fn set_chosen(&mut self, which: Range<usize>, chosen: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.chosen[which].fill(chosen);
        self.write_script(window, cx);
    }

    fn write_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let script = self.comparison.as_ref().map(|comparison| comparison.script(|index| self.chosen[index]));
        let script = script.unwrap_or_default();
        self.script.update(cx, |editor, cx| editor.set_text(script, window, cx));
        cx.notify();
    }

    /// Asks the app to run the SQL. It shows it once more, with what will be lost.
    fn apply(&mut self, cx: &mut Context<Self>) {
        let (Some(comparison), Some(schema)) = (&self.comparison, &self.target.place.schema) else { return };
        let statements = comparison.migration(|index| self.chosen[index]);
        let chosen = comparison.differences.iter().zip(&self.chosen).filter(|(_, chosen)| **chosen);
        let lost: Vec<&str> =
            chosen.filter(|(found, _)| found.loses_data()).map(|(found, _)| found.name.as_str()).collect();
        let warning = (!lost.is_empty()).then(|| tr!("Data is deleted in {names}.", names = lost.join(", ")));
        cx.emit(Action::Migrate { source: self.source.id, schema: schema.clone(), statements, warning });
    }

    /// Asks the app to write the files, with a list of them in front of that.
    fn update_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(comparison) = self.comparison.clone() else { return };
        let source = self.source.id;
        let job = self.workspace.read(cx).backend.file_changes(&self.source, comparison, self.chosen.clone());
        self.writing = Some(cx.spawn_in(window, async move |tab, cx| {
            let Ok(result) = job.await else { return };
            let _ = tab.update(cx, |tab, cx| {
                tab.writing = None;
                cx.emit(match result {
                    Ok(changes) => Action::WriteFiles { source, changes },
                    Err(error) => Action::error(error.message),
                });
                cx.notify();
            });
        }));
        cx.notify();
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    fn places(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let engine = self.source.engine;
        let this = cx.weak_entity();
        let on_target = move |side: ObjectPlace, window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |tab, cx| tab.choose(side, tab.model.clone(), window, cx));
        };
        let this = cx.weak_entity();
        let on_model = move |side: ObjectPlace, window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |tab, cx| tab.choose(tab.target.clone(), side, window, cx));
        };
        let has_tables = self.subject.is_none_or(|subject| subject == ObjectType::Table);
        let [changed, matched] = match has_tables {
            true => [tr!("Table to change"), tr!("Table to match")],
            false => [tr!("Object to change"), tr!("Object to match")],
        };
        let target = [tr!("Data source to change"), tr!("Schema to change"), changed];
        let target = self.picker(target, &self.target, engine, on_target, cx);
        let model = [tr!("Data source to match"), tr!("Schema to match"), matched];
        let model = self.picker(model, &self.model, engine, on_model, cx);
        h_flex()
            .gap(dp(8.))
            .child(small_text(tr!("Change"), colors.text_muted))
            .child(target)
            .child(small_text(tr!("to match"), colors.text_muted))
            .child(model)
    }

    fn picker(
        &self,
        names: [&'static str; 3],
        side: &ObjectPlace,
        engine: Engine,
        on_choose: impl Fn(ObjectPlace, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> Div {
        let fits = move |source: &DataSource| source.engine == engine;
        if let Some(subject) = self.subject {
            return object_picker(names, side, &self.workspace, fits, subject, on_choose, cx);
        }
        let on_choose = move |place, window: &mut Window, cx: &mut App| {
            on_choose(ObjectPlace { place, name: None }, window, cx);
        };
        place_picker([names[0], names[1]], &side.place, &self.workspace, fits, on_choose, cx)
    }

    fn summary(&self, comparison: &Comparison, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let (all, chosen) = (self.chosen.len(), self.chosen.iter().filter(|chosen| **chosen).count());
        let every = Checkbox::new("every")
            .accessibility_label(tr!("Choose all differences"))
            .checked(all > 0 && chosen == all)
            .indeterminate(chosen > 0 && chosen < all)
            .disabled(all == 0)
            .on_change(cx.listener(move |tab, on, window, cx| tab.set_chosen(0..all, *on, window, cx)));
        let text = match all {
            0 => tr!("Both have the same structure").to_owned(),
            _ => tr!("{differences}, {count} chosen", differences = counted(all, "difference"), count = chosen),
        };
        let left_out = comparison.left_out();
        let left_out = (!left_out.is_empty()).then(|| {
            let text = SharedString::from(tr!("Not compared: {names}", names = left_out.join(", ")));
            let tooltip = text.clone();
            small_text(text, colors.warning)
                .flex_1()
                .min_w_0()
                .truncate()
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        });
        toolbar(cx)
            .px(dp(12.))
            .gap(dp(8.))
            .when(all > 0, |bar| bar.child(every))
            .child(small_text(text, colors.text_muted))
            .children(left_out)
    }

    fn line(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let Some(comparison) = &self.comparison else { return div().into_any_element() };
        let row = h_flex().id(("line", index)).w_full().h(ROW_HEIGHT).px(dp(12.)).gap(dp(8.)).whitespace_nowrap();
        let (text, row) = match self.lines[index] {
            Line::Difference(index) => {
                let found = &comparison.differences[index];
                let name = describe(found);
                let label = format!("{} {name}", change_label(found.change));
                let check = Checkbox::new(("difference", index))
                    .accessibility_label(label.clone())
                    .checked(self.chosen[index])
                    .on_change(cx.listener(move |tab, on, window, cx| {
                        tab.set_chosen(index..index + 1, *on, window, cx);
                    }));
                let change = div().w(dp(52.)).flex_none().text_color(change_color(found.change, &colors));
                let loses = found.loses_data().then(|| small_text(tr!("deletes data"), colors.warning));
                let row = row
                    .child(check)
                    .child(change.child(change_label(found.change)))
                    .child(div().min_w_0().truncate().child(name))
                    .children(loses);
                (None, row)
            }
            Line::Detail(index, detail) => {
                let detail = &comparison.differences[index].details[detail];
                let (sign, color) = match detail.change {
                    Change::Create => ("+", colors.success),
                    Change::Drop => ("−", colors.danger),
                    Change::Alter => ("~", colors.link),
                };
                let sign = div().w(dp(10.)).flex_none().text_color(color).child(sign);
                let text = div().min_w_0().truncate().text_color(colors.text_muted).child(detail.text.clone());
                (Some(detail.text.clone()), row.pl(dp(96.)).child(sign).child(text))
            }
            Line::Problem(index, problem) => {
                let text = comparison.differences[index].problems[problem].clone();
                let text = language::message(&text).into_owned();
                let icon = Icon::new(IconName::TriangleAlert).size(dp(14.)).text_color(colors.warning);
                let shown = div().min_w_0().truncate().text_color(colors.warning).child(text.clone());
                (Some(text), row.pl(dp(92.)).child(icon).child(shown))
            }
        };
        row.hover(|style| style.bg(colors.hover))
            .when_some(text, |row, text| row.tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx)))
            .into_any_element()
    }

    fn differences(&self, cx: &mut Context<Self>) -> Div {
        let Some(comparison) = &self.comparison else {
            let hint = match (&self.loading, &self.error) {
                (None, None) => match self.subject {
                    None => tr!("Choose a schema to compare with"),
                    Some(ObjectType::Table | ObjectType::TableOrView) => tr!("Choose a table to compare with"),
                    Some(ObjectType::View | ObjectType::Routine(_)) => tr!("Choose an object to compare with"),
                },
                _ => "",
            };
            let colors = palette(cx);
            return h_flex().size_full().justify_center().text_color(colors.text_muted).child(spoken(hint));
        };
        let lines =
            cx.processor(|tab, range: Range<usize>, _, cx| range.map(|index| tab.line(index, cx)).collect::<Vec<_>>());
        let list = uniform_list("differences", self.lines.len(), lines).track_scroll(&self.scroll).size_full();
        let list = div().flex_1().min_h_0().child(list).vertical_scrollbar(&self.scroll);
        v_flex().size_full().child(self.summary(comparison, cx)).child(list)
    }

    fn migration(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let enabled = self.chosen.contains(&true);
        let console = Button::new("console").label(tr!("Open in Console")).small().disabled(!enabled).on_click(
            cx.listener(|tab, _, _, cx| {
                let sql = tab.script.read(cx).text(cx);
                cx.emit(Action::NewQuery { source: tab.source.id, sql });
            }),
        );
        let is_written = self.source.is_written();
        let label = if is_written { tr!("Update Files…") } else { tr!("Apply…") };
        let apply = Button::new("apply").label(label).small().primary().disabled(!enabled || self.writing.is_some());
        let apply = apply.on_click(cx.listener(move |tab, _, window, cx| match is_written {
            true => tab.update_files(window, cx),
            false => tab.apply(cx),
        }));
        let bar = toolbar(cx)
            .pl(dp(12.))
            .gap(dp(8.))
            .border_t_1()
            .child(small_text(tr!("SQL for what is chosen"), colors.text_muted))
            .child(div().flex_1())
            .when(!is_written, |bar| bar.child(console))
            .child(apply);
        v_flex().size_full().child(bar).child(div().flex_1().min_h_0().child(self.script.clone()))
    }
}

/// As in "Function total(integer)".
fn describe(found: &Difference) -> String {
    let arguments = match found.kind.is_routine() {
        true => format!("({})", found.arguments),
        false => String::new(),
    };
    format!("{} {}{arguments}", language::message(found.kind.label()), found.name)
}

fn change_label(change: Change) -> &'static str {
    match change {
        Change::Create => tr!("Create"),
        Change::Drop => tr!("Drop"),
        Change::Alter => tr!("Change"),
    }
}

fn change_color(change: Change, colors: &Palette) -> Hsla {
    match change {
        Change::Create => colors.success,
        Change::Drop => colors.danger,
        Change::Alter => colors.link,
    }
}

impl Render for CompareTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.compared.as_ref().is_some_and(|places| places.iter().all(Option::is_some));
        let reload = icon_button(IconName::RefreshCw, tr!("Reload"), ready, cx)
            .on_click(cx.listener(|tab, _, window, cx| tab.load(window, cx)));
        let swap = icon_button(IconName::ArrowLeftRight, tr!("Swap"), self.model.place.source.is_some(), cx)
            .on_click(cx.listener(|tab, _, window, cx| tab.choose(tab.model.clone(), tab.target.clone(), window, cx)));
        let bar = toolbar(cx)
            .child(reload)
            .child(swap)
            .child(toolbar_separator(cx))
            .child(self.places(cx))
            .when(self.loading.is_some(), |bar| bar.child(spinner(cx)));
        let error = self.error.clone().map(|error| error_bar(error, cx));
        let panels = v_resizable("compare-split")
            .child(resizable_panel().size_range(px(100.)..px(4000.)).child(self.differences(cx)))
            .child(resizable_panel().size(px(300.)).size_range(px(80.)..px(2000.)).child(self.migration(cx)));
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .child(bar)
            .children(error)
            .child(div().flex_1().min_h_0().w_full().child(panels))
    }
}
