//! Backs up and restores with the programs that come with a database, such as `pg_dump`.

use std::path::PathBuf;

use gpui_kit::{
    App, Context, Entity, SharedString, Subscription, Task, Window,
    assets::IconName,
    component::{
        button::Button,
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{
    DataSource, Engine, Result,
    client_tools::{Content, Installed, Job, Tool, ToolRun},
};

use crate::{
    backend::Work,
    dump_dialog::file_name,
    files::choose_file,
    language::{self, tr},
    settings::{self, settings},
    source_dialog::row,
    theme::{code_font, dp, palette},
    widgets::{choice, dialog_button, icon_label, small_text, spinner, spoken},
    work_dialog::{Done, Words, WorkDialog, WorkForm},
    workspace::Workspace,
};

pub struct ToolForm {
    source: DataSource,
    workspace: Entity<Workspace>,
    tool: Tool,
    job: Job,
    replaces: bool,
    with_owners: bool,
    more: Entity<InputState>,
    path: PathBuf,
    /// `None` while they are looked for.
    programs: Option<Vec<Installed>>,
    chosen: usize,
    /// Why the program that the user has chosen is none.
    problem: Option<SharedString>,
    _typed: Subscription,
    _looking: Task<()>,
}

impl ToolForm {
    /// Without a schema, this backs up a whole database.
    pub fn back_up(
        source: DataSource,
        (schema, table): (Option<String>, Option<String>),
        path: PathBuf,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(Done, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(tool) = Tool::dump(source.engine) else { return };
        let name = table.as_ref().or(schema.as_ref()).cloned().unwrap_or_else(|| database(&source));
        let words = Words {
            title: tr!("Back Up {name} to {file}", name, file = file_name(&path)),
            button: tr!("Back Up"),
            noun: "kilobyte",
            undone: "",
        };
        let is_sql = path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("sql"));
        let job = Job::Backup {
            schema,
            table,
            content: Content::Everything,
            is_archive: tool == Tool::PgDump && !is_sql,
            with_inserts: false,
            with_routines: true,
        };
        Self::open(words, source, tool, job, path, workspace, on_done, window, cx);
    }

    pub fn restore(
        source: DataSource,
        schema: Option<String>,
        path: PathBuf,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(Done, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<()> {
        let Some(tool) = Tool::restore(source.engine, &path)? else { return Ok(()) };
        let name = schema.clone().unwrap_or_else(|| database(&source));
        let words = Words {
            title: tr!("Restore {file} into {name}", file = file_name(&path), name),
            button: tr!("Restore Backup"),
            noun: "kilobyte",
            undone: "",
        };
        let job = Job::Restore { schema, is_together: source.engine == Engine::Postgres };
        Self::open(words, source, tool, job, path, workspace, on_done, window, cx);
        Ok(())
    }

    #[expect(clippy::too_many_arguments, reason = "only the two above call it")]
    fn open(
        words: Words,
        source: DataSource,
        tool: Tool,
        job: Job,
        path: PathBuf,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(Done, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let form = cx.new(|cx| {
            let chosen = settings(cx).programs.get(tool.name()).cloned();
            let looking = workspace.read(cx).backend.installed(tool, chosen.clone());
            let looking = cx.spawn(async move |form, cx| {
                let Ok(programs) = looking.await else { return };
                let _ = form.update(cx, |form: &mut Self, cx| {
                    form.chosen =
                        programs.iter().position(|program| Some(&program.path) == chosen.as_ref()).unwrap_or(0);
                    form.programs = Some(programs);
                    cx.notify();
                });
            });
            let example = match tool {
                Tool::PgDump => "--exclude-table=logs",
                Tool::MysqlDump => "--ignore-table=shop.logs",
                Tool::PgRestore | Tool::Psql | Tool::Mysql => "",
            };
            let more = cx.new(|cx| InputState::new(window, cx).placeholder(example));
            let typed = cx.subscribe(&more, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            Self {
                source,
                workspace: workspace.clone(),
                tool,
                job,
                replaces: false,
                with_owners: true,
                more,
                path,
                programs: None,
                chosen: 0,
                problem: None,
                _typed: typed,
                _looking: looking,
            }
        });
        WorkDialog::open(words, dp(680.), (form, None), workspace, on_done, window, cx);
    }

    fn run(&self, cx: &App) -> Option<ToolRun> {
        Some(ToolRun {
            tool: self.tool,
            program: self.programs.as_ref()?.get(self.chosen)?.clone(),
            job: self.job.clone(),
            replaces: self.replaces,
            with_owners: self.with_owners,
            more: self.more.read(cx).value().to_string(),
            path: self.path.clone(),
        })
    }

    /// Lets the user show where the program is, and remembers that.
    fn browse(window: &Window, cx: &mut Context<Self>) {
        choose_file(window, cx, |form, path, _, cx| {
            let asked = form.workspace.read(cx).backend.ask_program(path);
            form._looking = cx.spawn(async move |form, cx| {
                let Ok(result) = asked.await else { return };
                let _ = form.update(cx, |form, cx| {
                    match result {
                        Ok(program) => form.use_program(program, cx),
                        Err(error) => form.problem = Some(language::message(&error.message).into_owned().into()),
                    }
                    cx.notify();
                });
            });
        });
    }

    fn use_program(&mut self, program: Installed, cx: &mut Context<Self>) {
        let (name, path) = (self.tool.name().to_owned(), program.path.clone());
        let saved = settings::change(&self.workspace, cx, |settings| {
            settings.programs.insert(name, path);
        });
        self.problem = saved.err().map(|error| error.message.into());
        let programs = self.programs.get_or_insert_default();
        programs.retain(|known| known.path != program.path);
        programs.insert(0, program);
        self.chosen = 0;
    }

    fn check(&self, label: &'static str, on: bool, change: fn(&mut Self, bool), cx: &mut Context<Self>) -> Checkbox {
        Checkbox::new(label).label(label).checked(on).on_change(cx.listener(move |form, on: &bool, _, cx| {
            change(form, *on);
            cx.notify();
        }))
    }

    /// What can be chosen for this program.
    fn options(&self, cx: &mut Context<Self>) -> Vec<Checkbox> {
        let is_postgres = matches!(self.tool, Tool::PgDump | Tool::PgRestore | Tool::Psql);
        let mut options = Vec::new();
        match &self.job {
            Job::Backup { content, is_archive, with_inserts, with_routines, table, .. } => {
                if is_postgres {
                    let set = |form: &mut Self, on: bool| {
                        if let Job::Backup { is_archive, .. } = &mut form.job {
                            *is_archive = on;
                        }
                    };
                    options.push(self.check(tr!("An archive for pg_restore, smaller than SQL"), *is_archive, set, cx));
                    options.push(self.owners(cx));
                }
                if !is_archive && *content != Content::Rows {
                    let set = |form: &mut Self, on| form.replaces = on;
                    options.push(self.check(tr!("The file first drops what is there"), self.replaces, set, cx));
                }
                if !is_archive && *content != Content::Structure {
                    let set = |form: &mut Self, on: bool| {
                        if let Job::Backup { with_inserts, .. } = &mut form.job {
                            *with_inserts = on;
                        }
                    };
                    options.push(self.check(tr!("An INSERT with column names for each row"), *with_inserts, set, cx));
                }
                if !is_postgres && table.is_none() && *content != Content::Rows {
                    let set = |form: &mut Self, on: bool| {
                        if let Job::Backup { with_routines, .. } = &mut form.job {
                            *with_routines = on;
                        }
                    };
                    options.push(self.check(tr!("Routines and events"), *with_routines, set, cx));
                }
            }
            Job::Restore { is_together, .. } if is_postgres => {
                let set = |form: &mut Self, on: bool| {
                    if let Job::Restore { is_together, .. } = &mut form.job {
                        *is_together = on;
                    }
                };
                options.push(self.check(tr!("Undo everything if something fails"), *is_together, set, cx));
                if self.tool == Tool::PgRestore {
                    let set = |form: &mut Self, on| form.replaces = on;
                    options.push(self.check(tr!("First drop what is there"), self.replaces, set, cx));
                    options.push(self.owners(cx));
                }
            }
            Job::Restore { .. } => {}
        }
        options
    }

    fn owners(&self, cx: &mut Context<Self>) -> Checkbox {
        self.check(tr!("Owners and rights"), self.with_owners, |form, on| form.with_owners = on, cx)
    }

    fn program(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let form = cx.weak_entity();
        let browse = dialog_button(Button::new("browse").label(tr!("Browse…")), move |window, cx| {
            let _ = form.update(cx, |_, cx| Self::browse(window, cx));
        });
        let shown = match &self.programs {
            None => spinner(cx).into_any_element(),
            Some(programs) if programs.is_empty() => {
                let text = tr!("{program} is not installed, or in an unusual place", program = self.tool.name());
                small_text(text, palette(cx).danger).into_any_element()
            }
            Some(programs) => {
                let label = |program: &Installed| format!("{}  {}", program.version, program.path.display());
                let labels: Vec<SharedString> = programs.iter().map(|program| label(program).into()).collect();
                let form = cx.entity();
                choice(
                    tr!("Program"),
                    0..programs.len(),
                    self.chosen,
                    move |index| labels[index].clone(),
                    move |index, _, cx| {
                        form.update(cx, |form, cx| {
                            form.chosen = index;
                            cx.notify();
                        });
                    },
                )
                .into_any_element()
            }
        };
        h_flex().gap(dp(8.)).child(div().flex_1().min_w_0().child(shown)).child(browse)
    }
}

/// A server has many databases, and only one of them is meant.
fn database(source: &DataSource) -> String {
    match source.parent {
        None if !source.database.is_empty() => format!("{} / {}", source.name, source.database),
        _ => source.title(),
    }
}

impl WorkForm for ToolForm {
    fn work(&self, cx: &App) -> Option<(DataSource, Work)> {
        Some((self.source.clone(), Work::Tool(Box::new(self.run(cx)?))))
    }
}

impl Render for ToolForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let content = match self.job {
            Job::Backup { content, .. } => {
                let form = cx.entity();
                let label = |content| match content {
                    Content::Everything => tr!("Structure and rows").into(),
                    Content::Structure => tr!("Only the structure").into(),
                    Content::Rows => tr!("Only the rows").into(),
                };
                let choose = move |wanted, _: &mut Window, cx: &mut App| {
                    form.update(cx, |form, cx| {
                        if let Job::Backup { content, .. } = &mut form.job {
                            *content = wanted;
                        }
                        cx.notify();
                    });
                };
                Some(row(tr!("Content"), choice(tr!("Content"), Content::ALL, content, label, choose)))
            }
            Job::Restore { .. } => None,
        };
        let options = v_flex().gap(dp(6.)).children(self.options(cx));
        let more = Input::new(&self.more).aria_label(tr!("More arguments"));
        let command = self.run(cx).map(|run| {
            div()
                .p(dp(10.))
                .rounded(dp(6.))
                .bg(colors.island)
                .font_family(code_font(cx))
                .child(spoken(run.text()).whitespace_normal())
        });
        // Both have commands for that, and run them wherever they stand in a file.
        let warning = matches!(self.tool, Tool::Psql | Tool::Mysql).then(|| {
            let text = tr!(
                "Only restore files that you trust: {program} also runs commands for this computer that are in them.",
                program = self.tool.name()
            );
            small_text(text, colors.text_muted).whitespace_normal()
        });
        let problem = self.problem.clone().map(|text| icon_label(IconName::CircleAlert, text, colors.danger));
        v_flex()
            .gap(dp(10.))
            .child(row(tr!("Program"), self.program(cx)))
            .children(problem)
            .children(content)
            .child(row("", options))
            .child(row(tr!("More arguments"), more))
            .children(command)
            .children(warning)
    }
}
