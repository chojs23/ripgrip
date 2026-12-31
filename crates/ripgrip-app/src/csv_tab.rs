//! The tab for a file with separated values. Its rows are edited as those of a table, and saved into the file.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, SharedString, Subscription, Task, Window,
    assets::IconName,
    component::{
        Disableable as _, Sizable as _, Size,
        button::{Button, ButtonVariants as _},
        input::{InputEvent, InputState},
        menu::PopupMenuItem,
        v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{
    Charset, CsvStyle, DataSource, DbError, Ended, ErrorKind, ResultSet, TabContent,
    csv::DELIMITERS,
    csv_table::{CsvRow, CsvTable},
    export,
};

use crate::{
    action::{Action, CopiedResult},
    app::OpenCsvFormats,
    data_view::{DataEvent, DataView, notes, panel_toggles, picture_toggles, row_buttons, totals, view_options},
    files::{choose_new_file, file_name, modified},
    import_dialog::delimiter_name,
    language::{self, counted, tr},
    results::{Target, copy_as, export_menus, exported},
    settings::{self, settings},
    table_data::TableData,
    theme::{dp, palette},
    widgets::{
        Question, ask, bottom_bar, error_bar, icon_button, opens_menu, rows_filter, small_text, spinner,
        tinted_icon_button, toolbar_separator,
    },
    workspace::Workspace,
};

/// All rows are in memory, and take several times as much there.
const MAX_SIZE: u64 = 100 * 1024 * 1024;

pub struct CsvTab {
    /// Its engine tells how the rows are copied as SQL.
    pub source: DataSource,
    workspace: Entity<Workspace>,
    path: PathBuf,
    /// How the user wants the file to be read. Without this, the file tells.
    style: Option<CsvStyle>,
    table: Option<Arc<CsvTable>>,
    /// The time of the last change that the app knows about.
    modified: Option<SystemTime>,
    data: Entity<DataView>,
    filter: Entity<InputState>,
    error: Option<String>,
    /// Reads or writes the file.
    work: Option<Task<()>>,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<Action> for CsvTab {}

impl Focusable for CsvTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.data.focus_handle(cx)
    }
}

type Read = Result<(CsvTable, ResultSet), DbError>;

fn read(path: &Path, style: Option<CsvStyle>) -> Read {
    let size = fs::metadata(path)?.len();
    if size > MAX_SIZE {
        let problem = tr!("The file is too large to edit as a table, which takes up to 100 MB");
        return Err(DbError::new(ErrorKind::Io, problem));
    }
    CsvTable::read(&fs::read(path)?, style)
}

impl CsvTab {
    pub fn new(
        workspace: &Entity<Workspace>,
        source: DataSource,
        path: PathBuf,
        style: Option<CsvStyle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = path.file_stem().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        let data = cx.new(|cx| DataView::new(TableData::default(), source.engine, name, window, cx));
        let filter = cx.new(|cx| InputState::new(window, cx).clean_on_escape());
        settings::hint(&filter, || tr!("Filter loaded rows"), window, cx);
        let subscriptions = [
            cx.subscribe_in(&data, window, |tab, _, event: &DataEvent, window, cx| match event {
                &DataEvent::Sort { column, adds } => tab.data.update(cx, |data, cx| data.sort(column, adds, cx)),
                DataEvent::Submit(_) => tab.save_after_check(window, cx),
                DataEvent::Tell(status) => cx.emit(Action::Status(status.clone())),
                DataEvent::Reverted => tab.error = None,
                // There is no database behind the rows.
                _ => {}
            }),
            cx.observe(&data, |_, _, cx| cx.notify()),
            cx.subscribe(&filter, |tab, filter, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let filter = filter.read(cx).value().to_string();
                    tab.data.update(cx, |data, cx| data.arrange(cx, |arrangement| arrangement.filter = filter));
                }
            }),
        ];
        let mut tab = Self {
            source,
            workspace: workspace.clone(),
            path,
            style: style.clone(),
            table: None,
            modified: None,
            data,
            filter,
            error: None,
            work: None,
            _subscriptions: subscriptions,
        };
        tab.read(style, cx);
        tab
    }

    pub fn content(&self) -> TabContent {
        TabContent::Csv { path: self.path.clone(), style: self.style.clone() }
    }

    pub fn follow_name(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.path = path;
        cx.notify();
    }

    pub fn has_changes(&self, cx: &App) -> bool {
        self.data.read(cx).unsaved(cx) > 0
    }

    pub fn unsaved(&self, cx: &App) -> Option<String> {
        self.has_changes(cx).then(|| tr!("{name} has changes that are not saved.", name = file_name(&self.path)))
    }

    // ------------------------------------------------------------------------
    // Reading
    // ------------------------------------------------------------------------

    fn read(&mut self, style: Option<CsvStyle>, cx: &mut Context<Self>) {
        let (path, modified, wanted) = (self.path.clone(), modified(&self.path), style.clone());
        self.work(
            cx,
            move || read(&path, style),
            move |tab, read, cx| {
                tab.modified = modified;
                // The way back from a style that does not fit is the one before.
                if read.is_ok() || tab.table.is_none() {
                    tab.style = wanted;
                }
                tab.show(read, cx);
            },
        );
    }

    /// Does something with the file, while nobody can change the rows.
    fn work<R: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> R + Send + 'static,
        then: impl FnOnce(&mut Self, R, &mut Context<Self>) + 'static,
    ) {
        self.data.update(cx, |data, cx| data.lock(true, cx));
        let done = cx.background_spawn(async move { work() });
        self.work = Some(cx.spawn(async move |tab, cx| {
            let done = done.await;
            let _ = tab.update(cx, |tab, cx| {
                tab.work = None;
                tab.data.update(cx, |data, cx| data.lock(false, cx));
                then(tab, done, cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn show(&mut self, read: Read, cx: &mut Context<Self>) {
        let (table, mut rows) = match read {
            Ok(read) => read,
            Err(error) => return self.error = Some(language::message(&error.message).into_owned()),
        };
        for (index, column) in rows.columns.iter_mut().enumerate().filter(|(_, column)| column.name.is_empty()) {
            column.name = tr!("Column {number}", number = index + 1);
        }
        self.data.update(cx, |view, cx| {
            let is_same = view.data(cx).result.columns.len() == rows.columns.len();
            let arrangement = view.data(cx).arrangement().clone();
            let arrangement = if is_same { arrangement } else { arrangement.without_columns() };
            view.replace(TableData::of_file(rows, arrangement), is_same, cx);
        });
        self.table = Some(Arc::new(table));
        self.error = None;
    }

    /// Reads the file again if another program has changed it. Unsaved changes win, and saving them asks first.
    pub fn follow_file(&mut self, cx: &mut Context<Self>) {
        if self.work.is_none() && self.changed_on_disk() && !self.has_changes(cx) {
            self.read(self.style.clone(), cx);
        }
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.read_as(self.style.clone(), window, cx);
    }

    fn read_as(&mut self, style: Option<CsvStyle>, window: &mut Window, cx: &mut Context<Self>) {
        let tab = cx.weak_entity();
        self.data.update(cx, |data, cx| {
            data.before_loading(window, cx, move |_, cx| {
                let _ = tab.update(cx, |tab, cx| tab.read(style.clone(), cx));
            });
        });
    }

    fn changed_on_disk(&self) -> bool {
        modified(&self.path).is_some_and(|now| Some(now) != self.modified)
    }

    // ------------------------------------------------------------------------
    // Saving
    // ------------------------------------------------------------------------

    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.update(cx, |data, cx| data.submit(window, cx));
    }

    fn save_after_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.changed_on_disk() {
            return self.write(self.path.clone(), cx);
        }
        let question = Question {
            title: tr!("Overwrite the File?"),
            message: tr!("{name} has changed on disk.", name = file_name(&self.path)),
            button: tr!("Overwrite"),
        };
        let tab = cx.weak_entity();
        ask(question, window, cx, move |_, cx| {
            let _ = tab.update(cx, |tab, cx| tab.write(tab.path.clone(), cx));
        });
    }

    pub fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        choose_new_file(&file_name(&self.path), window, cx, |tab, path, _, cx| tab.write(path, cx));
    }

    fn write(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.work.is_some() {
            return;
        }
        let Some((table, rows)) = self.rows(cx) else { return };
        let (store, to) = (self.workspace.read(cx).store.clone(), path.clone());
        let write = move || {
            let text = table.text_with(&rows)?;
            let bytes = table.encode(&text)?;
            fs::write(&to, &bytes)?;
            let kept = store.keep_before_edit(&to, table.text(), &text);
            Ok((modified(&to), CsvTable::read(&bytes, Some(table.style.clone())), kept))
        };
        self.work(cx, write, move |tab, written: Result<_, DbError>, cx| match written {
            Ok((modified, read, kept)) => {
                (tab.modified, tab.path) = (modified, path);
                tab.show(read, cx);
                cx.emit(match kept {
                    Ok(()) => Action::info(tr!("{name} saved", name = tab.path.display())),
                    Err(error) => Action::error(error.message),
                });
                cx.emit(Action::DataSaved);
            }
            Err(error) => tab.error = Some(language::message(&error.message).into_owned()),
        });
    }

    fn rows(&self, cx: &App) -> Option<(Arc<CsvTable>, Vec<CsvRow>)> {
        Some((self.table.clone()?, self.data.read(cx).data(cx).file_rows()))
    }

    /// Keeps what is not saved as a version of the file, because the app is about to end.
    pub fn keep_version(&self, cx: &mut Context<Self>) {
        let Some((table, rows)) = self.rows(cx) else { return };
        let store = &self.workspace.read(cx).store;
        let kept = table.text_with(&rows).and_then(|text| store.keep_version(&self.path, &text, Ended::Edited));
        if let Err(error) = kept {
            cx.emit(Action::error(error.message));
        }
    }

    // ------------------------------------------------------------------------
    // Copying the rows
    // ------------------------------------------------------------------------

    fn export(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        let (engine, name) = (self.source.engine, self.data.read(cx).table.clone());
        let data = self.data.read(cx).data(cx);
        let result = &data.result;
        match target {
            Target::Clipboard(format) => {
                let table = data.exported(&name, &data.columns_for(false), settings(cx).export);
                for action in copy_as(result, format, engine, table) {
                    cx.emit(action);
                }
            }
            Target::Options(options) => cx.emit(Action::ChangeExport(options)),
            Target::Table => {
                let result = CopiedResult::new(name, result, None, engine);
                cx.emit(Action::CopyResult { source: self.source.id, result });
            }
            Target::File(format) => {
                choose_new_file(&format.file_name(&name), window, cx, move |tab, path, _, cx| {
                    let data = tab.data.read(cx).data(cx);
                    let table = data.exported(&name, &data.columns_for(false), settings(cx).export);
                    let saved = export::save(&data.result, &path, format, engine, table);
                    cx.emit(exported(saved.map(|outcome| (path, outcome))));
                });
            }
        }
    }

    // ------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------

    /// Tells what separates the values, and changes how the file is read.
    fn style_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.table.as_ref().map(|table| table.style.clone()).or(self.style.clone()).unwrap_or_default();
        let usual = DELIMITERS.map(|delimiter| {
            let style = CsvStyle { delimiter: delimiter.into(), quote: '"', ..current.clone() };
            (SharedString::from(delimiter_name(delimiter)), style)
        });
        let own = settings(cx).csv_styles.iter().map(|own| {
            let CsvStyle { delimiter, quote, has_header, .. } = *own;
            (own.name.clone().into(), CsvStyle { delimiter, quote, has_header, ..current.clone() })
        });
        let known: Vec<(SharedString, CsvStyle)> = usual.into_iter().chain(own).collect();
        let marks = |style: &CsvStyle| (style.delimiter, style.quote);
        let label = known.iter().find(|(_, style)| marks(style) == marks(&current)).map(|(name, _)| name.clone());
        let button = Button::new("csv-style").ghost().with_size(Size::Small).dropdown_caret(true);
        let button = button
            .label(label.unwrap_or_else(|| current.delimiter_text().into()))
            .accessibility_label(tr!("Delimiter"))
            .disabled(self.work.is_some());
        let tab = cx.weak_entity();
        opens_menu(button, move |menu, _, _| {
            let item = |label: SharedString, is_on: bool, style: CsvStyle| {
                let tab = tab.clone();
                PopupMenuItem::new(label).checked(is_on).on_click(move |_, window, cx| {
                    let _ = tab.update(cx, |tab, cx| tab.read_as(Some(style.clone()), window, cx));
                })
            };
            let menu = known.iter().fold(menu.label(tr!("Delimiter")), |menu, (name, style)| {
                menu.item(item(name.clone(), marks(style) == marks(&current), style.clone()))
            });
            let turned = CsvStyle { has_header: !current.has_header, ..current.clone() };
            let names = item(tr!("First row has the names").into(), current.has_header, turned);
            let menu = menu.separator().item(names).separator().label(tr!("Read Again As"));
            let menu = Charset::ALL.into_iter().fold(menu, |menu, charset| {
                let style = CsvStyle { charset, ..current.clone() };
                menu.item(item(charset.label().into(), charset == current.charset, style))
            });
            menu.separator().menu(tr!("CSV Formats…"), Box::new(OpenCsvFormats))
        })
    }
}

impl Render for CsvTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let idle = self.work.is_none() && self.table.is_some();
        let count = counted(self.data.read(cx).data(cx).row_total(), "row");
        let save = tinted_icon_button(IconName::Save, tr!("Save"), idle && self.has_changes(cx), colors.success, cx);
        let save = save.on_click(cx.listener(|tab, _, window, cx| tab.save(window, cx)));
        let tab = cx.weak_entity();
        let exports =
            export_menus(self.source.engine, self.data.read(cx).data(cx), true, cx, move |target, window, cx| {
                let _ = tab.update(cx, |tab, cx| tab.export(target, window, cx));
            });
        let as_text = icon_button(IconName::FileText, tr!("Edit as Text"), self.work.is_none(), cx).on_click(
            cx.listener(|tab, _, _, cx| cx.emit(Action::EditFile { path: tab.path.clone(), as_table: false })),
        );
        let filter = rows_filter(&self.filter);
        let bar = bottom_bar(cx)
            .child(div().px(dp(4.)).child(small_text(count, colors.text)))
            .child(toolbar_separator(cx))
            .child(row_buttons(&self.data, idle, window, cx))
            .child(save)
            .child(toolbar_separator(cx))
            .child(self.style_menu(cx))
            .child(exports)
            .children(self.work.is_some().then(|| spinner(cx)))
            .child(totals(&self.data, cx))
            .children(notes(&self.data, window, cx))
            .child(filter)
            .child(view_options(&self.data, cx))
            .child(picture_toggles(&self.data, window, cx))
            .child(panel_toggles(&self.data, window, cx))
            .child(as_text);
        v_flex()
            .size_full()
            .children(self.error.clone().map(|error| error_bar(error, cx)))
            .child(div().flex_1().min_h_0().w_full().child(self.data.clone()))
            .child(bar)
    }
}
