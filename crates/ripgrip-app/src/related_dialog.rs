//! Writes some rows into an SQL file, together with the rows of other tables that belong to them.

use std::{collections::HashSet, path::PathBuf, sync::Arc};

use gpui_kit::{
    App, Context, Div, Entity, Role, SharedString, Window,
    base::TestSupportExt as _,
    component::{
        Disableable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        dialog::DialogId,
        h_flex, v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{
    DataSource,
    related::{Choice, ChosenRows, Related},
};

use crate::{
    action::{Action, Status, grouped},
    backend::{Command, Event, SessionHandle},
    files::{choose_new_file, file_name},
    language::{self, counted, tr},
    theme::{TEXT, dp, palette},
    widgets::{dialog_button, error_bar, plain, small_text, speaks, spinner, with_help},
    workspace::Workspace,
};

pub struct RelatedDialog {
    /// The name of the table that the user has chosen rows of.
    table: String,
    workspace: Entity<Workspace>,
    session: SessionHandle,
    /// `None` while the server is still looking.
    found: Option<Arc<Related>>,
    /// The number of rows so far.
    progress: usize,
    choice: Choice,
    /// How many rows of each table go into the file.
    counts: Vec<usize>,
    /// The tables with rows, the one of the user first.
    listed: Vec<usize>,
    /// Its columns are on the right side.
    current: usize,
    is_writing: bool,
    place: Option<DialogId>,
    error: Option<SharedString>,
}

impl Drop for RelatedDialog {
    fn drop(&mut self) {
        if self.found.is_none() {
            self.session.cancel();
        }
    }
}

impl RelatedDialog {
    pub fn open(
        rows: ChosenRows,
        source: &DataSource,
        workspace: &Entity<Workspace>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let backend = workspace.read(cx).backend.clone();
        let dialog = cx.new(|cx| {
            let session = backend.session(source, window, cx, Self::on_event);
            let table = rows.target.table.clone();
            let keys = workspace.read(cx).store.notes_of(source).unwrap_or_default();
            session.send(Command::FindRelated(Box::new(rows), keys));
            Self {
                table,
                workspace: workspace.clone(),
                session,
                found: None,
                progress: 0,
                choice: Choice { skips_existing: true, ..Choice::default() },
                counts: Vec::new(),
                listed: Vec::new(),
                current: 0,
                is_writing: false,
                place: None,
                error: None,
            }
        });
        let shown = dialog.clone();
        let place = window.open_dialog(cx, move |view, _, cx| {
            let enter = dialog.clone();
            plain(view, dp(640.), cx)
                .title(tr!("Export with Related Rows"))
                .child(dialog.clone())
                .on_ok(move |_, window, cx| {
                    enter.update(cx, |dialog, cx| dialog.save(window, cx));
                    false
                })
                .footer(Self::footer(&dialog, cx))
        });
        shown.update(cx, |dialog, _| dialog.place = Some(place));
        shown
    }

    fn footer(dialog: &Entity<Self>, cx: &App) -> Div {
        let this = dialog.read(cx);
        let total = this.found.is_some().then(|| counted(grouped(this.counts.iter().sum::<usize>() as u64), "row"));
        let cancel = dialog_button(Button::new("cancel").label(tr!("Cancel")), |window, cx| window.close_dialog(cx));
        let is_ready = this.found.is_some() && !this.is_writing;
        let (save, button) = (dialog.clone(), Button::new("ok").label(tr!("Save…")).primary().disabled(!is_ready));
        let save = dialog_button(button, move |window, cx| save.update(cx, |dialog, cx| dialog.save(window, cx)));
        h_flex()
            .gap(dp(8.))
            .children(total.map(|total| small_text(total, palette(cx).text_muted)))
            .child(div().flex_1())
            .child(cancel)
            .child(save)
    }

    fn on_event(&mut self, event: Event, _: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Progress(count) => self.progress = count,
            Event::RelatedFound(Ok(found)) => {
                self.counts = found.counts(&self.choice.left_out);
                self.choice.masked = found.personal_columns();
                let is_chosen = |table: &usize| found.tables()[*table].info.name == self.table;
                self.listed = (0..self.counts.len()).filter(|&table| self.counts[table] > 0).collect();
                self.listed.sort_by_key(|table| !is_chosen(table));
                self.current = self.listed.first().copied().unwrap_or_default();
                self.found = Some(Arc::new(*found));
            }
            Event::RelatedFound(Err(error)) => self.error = Some(language::message(&error.message).into_owned().into()),
            _ => return,
        }
        cx.notify();
    }

    fn include(&mut self, table: usize, is_in: bool, cx: &mut Context<Self>) {
        match is_in {
            true => self.choice.left_out.remove(&table),
            false => self.choice.left_out.insert(table),
        };
        if let Some(found) = &self.found {
            self.counts = found.counts(&self.choice.left_out);
        }
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.found.is_some() && !self.is_writing {
            choose_new_file(&format!("{}.sql", self.table), window, cx, Self::write);
        }
    }

    pub fn write(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(found) = self.found.clone() else { return };
        (self.is_writing, self.error) = (true, None);
        let (choice, name) = (self.choice.clone(), file_name(&path));
        let written = cx.background_spawn(async move { found.write(&choice, &path) });
        cx.spawn_in(window, async move |dialog, cx| {
            let written = written.await;
            let _ = dialog.update_in(cx, |dialog, window, cx| {
                dialog.is_writing = false;
                match written {
                    Ok(outcome) => {
                        let what = counted(grouped(outcome.count as u64), "row");
                        let text = tr!("{what} written to {file}", what, file = name);
                        let status = Action::Status(Status { text, is_error: false });
                        dialog.workspace.update(cx, |_, cx| cx.emit(status));
                        // Another dialog can have opened above it meanwhile.
                        if let Some(place) = dialog.place {
                            window.close_dialog_by_id(place, cx);
                        }
                    }
                    Err(error) => dialog.error = Some(format!("{name}: {}", error.message).into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Which tables go into the file, and how many rows of each.
    fn tables(&self, found: &Related, cx: &Context<Self>) -> Div {
        let colors = palette(cx);
        let schemas: HashSet<_> = self.listed.iter().map(|&table| &found.tables()[table].schema).collect();
        let rows = self.listed.iter().map(|&table| {
            let one = &found.tables()[table];
            let name: SharedString = match schemas.len() {
                1 => one.info.name.clone(),
                _ => format!("{}.{}", one.schema, one.info.name),
            }
            .into();
            let is_in = !self.choice.left_out.contains(&table);
            let more = if one.is_cut && is_in { "+" } else { "" };
            let count = format!("{}{more}", grouped(self.counts[table] as u64));
            let check = Checkbox::new(("include", table))
                .accessibility_label(name.clone())
                .checked(is_in)
                .disabled(!one.is_optional)
                .on_change(cx.listener(move |dialog, is_in: &bool, _, cx| dialog.include(table, *is_in, cx)));
            let label = speaks(h_flex().id(("table", table)), format!("{name}: {count}"))
                .role(Role::Button)
                .test_support()
                .flex_1()
                .min_w_0()
                .h_full()
                .gap(dp(8.))
                .cursor_pointer()
                .on_click(cx.listener(move |dialog, _, _, cx| {
                    dialog.current = table;
                    cx.notify();
                }))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(small_text(count, colors.text_muted));
            h_flex()
                .h(dp(28.))
                .flex_none()
                .px(dp(8.))
                .gap(dp(8.))
                .rounded(dp(4.))
                .map(|row| match table == self.current {
                    true => row.bg(colors.selected),
                    false => row.hover(|style| style.bg(colors.hover)),
                })
                .child(check)
                .child(label)
        });
        let is_cut = self.listed.iter().any(|&table| found.tables()[table].is_cut);
        let needed = tr!("Rows that others refer to are always included.");
        let help = match is_cut {
            true => format!("{needed} {}", tr!("With a +, there are more rows than the file can have.")),
            false => needed.to_owned(),
        };
        let title = with_help(small_text(tr!("Tables"), colors.text_muted), help, cx);
        let rows = v_flex().id("tables").flex_1().min_h_0().overflow_y_scroll().children(rows);
        v_flex().w(dp(300.)).flex_none().gap(dp(6.)).child(title).child(rows)
    }

    /// The columns of the current table that can be masked.
    fn columns(&self, found: &Related, cx: &Context<Self>) -> Div {
        let table = self.current;
        let columns = found.tables()[table].info.columns.iter().enumerate();
        let columns = columns.filter(|(column, _)| found.masking(table, *column).is_some()).map(|(column, info)| {
            Checkbox::new(("mask", column))
                .label(info.name.clone())
                .checked(self.choice.masked.contains(&(table, column)))
                .on_change(cx.listener(move |dialog, is_on: &bool, _, cx| {
                    match is_on {
                        true => dialog.choice.masked.insert((table, column)),
                        false => dialog.choice.masked.remove(&(table, column)),
                    };
                    cx.notify();
                }))
        });
        let help = tr!("Letters and digits are replaced by random ones. Values that are not text become NULL.");
        let title = with_help(small_text(tr!("Mask Values"), palette(cx).text_muted), help, cx);
        let columns = v_flex()
            // Each table starts at its top.
            .id(("columns", table))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(dp(3.))
            .gap(dp(8.))
            .children(columns);
        v_flex().flex_1().min_w_0().gap(dp(6.)).child(title).child(columns)
    }
}

impl Render for RelatedDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let error = self.error.clone().map(|error| error_bar(error, cx));
        let body = v_flex().text_size(TEXT).gap(dp(12.));
        let Some(found) = self.found.clone() else {
            let progress = self.error.is_none().then(|| {
                let count = counted(grouped(self.progress as u64), "row");
                let row = h_flex().h(dp(120.)).justify_center().gap(dp(8.)).child(spinner(cx));
                row.child(small_text(count, palette(cx).text_muted))
            });
            return body.children(progress).children(error);
        };
        let skip = Checkbox::new("skip")
            .label(tr!("Skip rows that already exist"))
            .checked(self.choice.skips_existing)
            .on_change(cx.listener(|dialog, is_on, _, cx| {
                dialog.choice.skips_existing = *is_on;
                cx.notify();
            }));
        let sides = h_flex()
            .h(dp(300.))
            .items_start()
            .gap(dp(16.))
            .child(self.tables(&found, cx).h_full())
            .child(self.columns(&found, cx).h_full());
        body.child(sides).child(skip).children(error)
    }
}
