//! Runs SQL files in one or several places, and keeps what to run for the next time.

use std::path::PathBuf;

use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable as _, Role, SharedString, Window,
    assets::IconName,
    base::TestSupportExt as _,
    component::{checkbox::Checkbox, h_flex, input::InputState, v_flex},
    div,
    prelude::*,
};
use ripgrip_db::{
    DataSource, Engine, SavedScript, ScriptTarget,
    script::{self, Script},
};

use crate::{
    backend::Work,
    dump_dialog::file_name,
    editor::SqlEditor,
    files::choose_files,
    language::{self, counted, tr},
    settings::{self, settings},
    source_dialog::row,
    theme::{ROW_HEIGHT, dp, palette},
    widgets::{choice, icon_button, small_text, text_field},
    work_dialog::{Done, Words, WorkDialog, WorkForm},
    workspace::Workspace,
};

/// Without a schema, the connection decides where names without one belong.
#[derive(Clone, PartialEq)]
struct Target {
    source: DataSource,
    schema: Option<String>,
}

pub struct ScriptForm {
    workspace: Entity<Workspace>,
    name: Entity<InputState>,
    paths: Vec<PathBuf>,
    targets: Vec<Target>,
    keep_going: bool,
    /// The one of the files that `preview` shows the start of.
    shown: usize,
    preview: Entity<SqlEditor>,
    /// Why nothing was saved.
    error: Option<String>,
}

fn can_run_files(source: &DataSource) -> bool {
    source.engine.is_relational() && !source.read_only && !source.is_written() && !source.joins
}

impl ScriptForm {
    pub fn open(
        target: Option<(DataSource, Option<String>)>,
        paths: Vec<PathBuf>,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(Vec<Done>, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let targets = target.map(|(source, schema)| Target { source, schema });
        let targets: Vec<Target> = targets.filter(|target| can_run_files(&target.source)).into_iter().collect();
        let form = cx.new(|cx| {
            let (id, engine) =
                targets.first().map_or((Default::default(), Engine::Postgres), |t| (t.source.id, t.source.engine));
            let preview = cx.new(|cx| SqlEditor::viewer(id, engine, workspace, window, cx).wrap_lines(window, cx));
            let name = cx.new(|cx| InputState::new(window, cx));
            let mut form = Self {
                workspace: workspace.clone(),
                name,
                paths,
                targets,
                keep_going: false,
                shown: 0,
                preview,
                error: None,
            };
            form.show(0, window, cx);
            form
        });
        let words = Words { title: tr!("Run SQL Files").into(), button: tr!("Run"), noun: "line", undone: "" };
        let focus = form.read(cx).paths.is_empty().then(|| form.read(cx).name.focus_handle(cx));
        WorkDialog::open_for_all(words, dp(720.), (form, focus), workspace, on_done, window, cx);
    }

    // ------------------------------------------------------------------------
    // Saved ones
    // ------------------------------------------------------------------------

    fn save(&mut self, cx: &mut Context<Self>) {
        let target = |Target { source, schema }: &Target| ScriptTarget {
            source: source.root(),
            database: source.parent.map(|_| source.database.clone()),
            schema: schema.clone(),
        };
        let script = SavedScript {
            name: self.name(cx),
            paths: self.paths.clone(),
            targets: self.targets.iter().map(target).collect(),
            keep_going: self.keep_going,
        };
        self.change_saved(cx, move |scripts| {
            match scripts.iter_mut().find(|known| known.name == script.name) {
                Some(known) => *known = script,
                None => scripts.push(script),
            }
            scripts.sort_by_key(|script| script.name.to_lowercase());
        });
    }

    fn change_saved(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Vec<SavedScript>)) {
        let saved = settings::change(&self.workspace.clone(), cx, |settings| change(&mut settings.scripts));
        self.error = saved.err().map(|error| language::message(&error.message).into_owned());
        cx.notify();
    }

    /// Data sources that are gone are left out.
    fn load(&mut self, script: SavedScript, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |field, cx| field.set_value(script.name, window, cx));
        let known = self.workspace.read(cx);
        let targets = script.targets.into_iter().filter_map(|ScriptTarget { source, database, schema }| {
            let root = known.source(source)?;
            let source = database.map_or_else(|| root.clone(), |name| root.for_database(&name));
            can_run_files(&source).then_some(Target { source, schema })
        });
        self.targets = targets.collect();
        (self.paths, self.keep_going) = (script.paths, script.keep_going);
        self.show(0, window, cx);
    }

    fn name(&self, cx: &App) -> String {
        self.name.read(cx).value().trim().to_owned()
    }

    fn saved(&self, cx: &mut Context<Self>) -> AnyElement {
        let (name, scripts) = (self.name(cx), &settings(cx).scripts);
        let is_known = scripts.iter().any(|script| script.name == name);
        let names: Vec<_> = scripts.iter().map(|script| Some(script.name.clone())).collect();
        let current = is_known.then(|| name.clone());
        let can_save = !name.is_empty() && !self.paths.is_empty();
        let save = icon_button(IconName::Save, tr!("Save Configuration"), can_save, cx)
            .on_click(cx.listener(|form, _, _, cx| form.save(cx)));
        let remove = icon_button(IconName::Trash, tr!("Delete Configuration"), is_known, cx).on_click(cx.listener(
            move |form, _, _, cx| form.change_saved(cx, |scripts| scripts.retain(|script| script.name != name)),
        ));
        let form = cx.weak_entity();
        let open = (!names.is_empty()).then(|| {
            let label = |name: Option<String>| name.map_or(tr!("Saved Configurations").into(), SharedString::from);
            choice(tr!("Saved Configurations"), names, current, label, move |name, window, cx| {
                let script = settings(cx).scripts.iter().find(|script| Some(&script.name) == name.as_ref()).cloned();
                let _ = form.update(cx, |form, cx| script.map(|script| form.load(script, window, cx)));
            })
        });
        let field = text_field(&self.name).aria_label(tr!("Name"));
        h_flex()
            .gap(dp(4.))
            .child(div().flex_1().min_w_0().child(field))
            .child(save)
            .child(remove)
            .children(open)
            .into_any_element()
    }

    // ------------------------------------------------------------------------
    // Files
    // ------------------------------------------------------------------------

    fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = index;
        let start = self.paths.get(index).map(|path| script::start(path));
        let start = start.transpose().unwrap_or_else(|error| Some(format!("-- {}", language::message(&error.message))));
        self.preview.update(cx, |preview, cx| preview.set_text(start.unwrap_or_default(), window, cx));
        cx.notify();
    }

    fn shift(&mut self, to: usize, cx: &mut Context<Self>) {
        self.paths.swap(self.shown, to);
        self.shown = to;
        cx.notify();
    }

    /// The files in the order in which they run.
    fn files(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let (shown, count) = (self.shown, self.paths.len());
        let rows = self.paths.iter().enumerate().map(|(index, path)| {
            h_flex()
                .id(("file", index))
                .role(Role::ListItem)
                .aria_label(file_name(path))
                .test_support()
                .h(ROW_HEIGHT)
                .px(dp(8.))
                .rounded(dp(4.))
                .when(index == shown, |row| row.bg(colors.selected))
                .when(index != shown, |row| row.hover(|style| style.bg(colors.hover)))
                .on_click(cx.listener(move |form, _, window, cx| form.show(index, window, cx)))
                .child(div().min_w_0().truncate().child(file_name(path)))
        });
        let list = v_flex().id("files").flex_1().min_w_0().max_h(dp(120.)).overflow_y_scroll().children(rows);
        let add = icon_button(IconName::Plus, tr!("Add Files…"), true, cx).on_click(cx.listener(|_, _, window, cx| {
            choose_files(window, cx, |form, paths, window, cx| {
                let first = form.paths.len();
                form.paths.extend(paths);
                form.show(first, window, cx);
            });
        }));
        let up = icon_button(IconName::ArrowUp, tr!("Up"), shown > 0, cx)
            .on_click(cx.listener(move |form, _, _, cx| form.shift(shown - 1, cx)));
        let down = icon_button(IconName::ArrowDown, tr!("Down"), shown + 1 < count, cx)
            .on_click(cx.listener(move |form, _, _, cx| form.shift(shown + 1, cx)));
        let remove = icon_button(IconName::Minus, tr!("Remove File"), count > 0, cx).on_click(cx.listener(
            move |form, _, window, cx| {
                form.paths.remove(shown);
                form.show(shown.min(count.saturating_sub(2)), window, cx);
            },
        ));
        let buttons = h_flex().flex_none().child(add).child(remove).child(up).child(down);
        h_flex().items_start().gap(dp(8.)).child(list).child(buttons).into_any_element()
    }

    // ------------------------------------------------------------------------
    // Targets
    // ------------------------------------------------------------------------

    /// Everything that files can run in, with the databases that are known by now.
    fn offered(&self, cx: &App) -> Vec<DataSource> {
        let known = self.workspace.read(cx);
        let all = known.sources().iter().flat_map(|source| known.with_databases(source.id));
        all.filter(|source| can_run_files(source)).cloned().collect()
    }

    fn add_target(&mut self, cx: &mut Context<Self>) {
        let offered = self.offered(cx);
        let is_new = |source: &&DataSource| !self.targets.iter().any(|target| target.source.id == source.id);
        let Some(source) = offered.iter().find(is_new).or(offered.first()) else { return };
        self.targets.push(Target { source: source.clone(), schema: None });
        self.follow_target(self.targets.len() - 1, cx);
    }

    /// Its schemas have to be there to choose from.
    fn follow_target(&mut self, index: usize, cx: &mut Context<Self>) {
        let source = self.targets[index].source.clone();
        self.workspace.update(cx, |workspace, cx| workspace.ensure_loaded(source.id, cx));
        if index == 0 {
            self.preview.update(cx, |preview, cx| preview.set_source(&source, cx));
        }
        cx.notify();
    }

    fn target(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Target { source, schema } = &self.targets[index];
        let mut offered = self.offered(cx);
        if !offered.iter().any(|known| known.id == source.id) {
            offered.push(source.clone());
        }
        let ids: Vec<_> = offered.iter().map(|source| source.id).collect();
        let titles: Vec<SharedString> = offered.iter().map(|source| source.title().into()).collect();
        let label = {
            let ids = ids.clone();
            move |id| ids.iter().position(|known| *known == id).map_or("".into(), |index| titles[index].clone())
        };
        let form = cx.weak_entity();
        let data_source = choice(tr!("Data Source"), ids, source.id, label, move |id, _, cx| {
            let Some(source) = offered.iter().find(|source| source.id == id).cloned() else { return };
            let _ = form.update(cx, |form, cx| {
                form.targets[index] = Target { source, schema: None };
                form.follow_target(index, cx);
            });
        });
        let catalog = self.workspace.read(cx).catalog(source.id);
        let mut schemas: Vec<Option<String>> = vec![None];
        schemas.extend(catalog.into_iter().flat_map(|catalog| catalog.schema_names()).cloned().map(Some));
        if !schemas.contains(schema) {
            schemas.push(schema.clone());
        }
        let form = cx.weak_entity();
        let label = |name: Option<String>| name.map_or(tr!("Default schema").into(), SharedString::from);
        let schema = choice(tr!("Schema"), schemas, schema.clone(), label, move |schema, _, cx| {
            let _ = form.update(cx, |form, cx| {
                form.targets[index].schema = schema;
                cx.notify();
            });
        });
        let remove = icon_button(IconName::Minus, tr!("Remove Target"), true, cx).on_click(cx.listener(
            move |form, _, _, cx| {
                form.targets.remove(index);
                cx.notify();
            },
        ));
        h_flex().id(("target", index)).gap(dp(4.)).child(data_source).child(schema).child(remove).into_any_element()
    }

    fn place(&self) -> String {
        match &self.targets[..] {
            [Target { source, schema: Some(schema) }] => tr!("{schema} of {source}", schema, source = source.title()),
            [Target { source, schema: None }] => source.title(),
            targets => counted(targets.len(), "target"),
        }
    }
}

impl WorkForm for ScriptForm {
    fn title(&self) -> Option<String> {
        let is_empty = self.paths.is_empty() || self.targets.is_empty();
        (!is_empty).then(|| tr!("Run {file} in {place}", file = files_name(&self.paths), place = self.place()))
    }

    fn work(&self, cx: &App) -> Option<(DataSource, Work)> {
        self.all_work(cx).into_iter().next()
    }

    fn all_work(&self, _: &App) -> Vec<(DataSource, Work)> {
        let targets = self.targets.iter().filter(|_| !self.paths.is_empty());
        let work = |target: &Target| {
            let script =
                Script { paths: self.paths.clone(), schema: target.schema.clone(), keep_going: self.keep_going };
            (target.source.clone(), Work::Script(script))
        };
        targets.map(work).collect()
    }
}

impl Render for ScriptForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let keep_going = Checkbox::new("keep-going")
            .label(tr!("Continue after errors"))
            .checked(self.keep_going)
            .on_change(cx.listener(|form, on, _, cx| {
                form.keep_going = *on;
                cx.notify();
            }));
        let preview =
            div().h(dp(220.)).rounded(dp(6.)).overflow_hidden().bg(colors.surface).child(self.preview.clone());
        let add = icon_button(IconName::Plus, tr!("Add Target"), true, cx)
            .on_click(cx.listener(|form, _, _, cx| form.add_target(cx)));
        let targets: Vec<_> = (0..self.targets.len()).map(|index| self.target(index, cx)).collect();
        let targets = v_flex().id("targets").flex_1().gap(dp(4.)).max_h(dp(140.)).overflow_y_scroll().children(targets);
        let targets =
            h_flex().items_start().gap(dp(8.)).child(targets).child(h_flex().w(dp(112.)).flex_none().child(add));
        v_flex()
            .gap(dp(10.))
            .child(row(tr!("Name"), self.saved(cx)))
            .child(row(tr!("Files"), self.files(cx)).items_start())
            .child(row(tr!("Run in"), targets).items_start())
            .child(preview)
            .child(keep_going)
            .children(self.error.clone().map(|error| small_text(error, colors.danger)))
    }
}

/// The name of the only file, or how many there are.
pub fn files_name(paths: &[PathBuf]) -> String {
    if let [path] = paths { file_name(path) } else { counted(paths.len(), "file") }
}
