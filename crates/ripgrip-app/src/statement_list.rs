//! Statements that were run, with a search and the whole text of the chosen one: the query history
//! of a data source, and all that the app has run itself.

use std::{
    ops::Range,
    rc::Rc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable as _, ScrollStrategy, SharedString, Subscription,
    UniformListScrollHandle, Window, actions,
    assets::IconName,
    component::{
        Icon, WindowExt as _, h_flex,
        input::{InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::{FluentBuilder as _, *},
    uniform_list,
};
use ripgrip_db::{DataSource, Engine, HistoryEntry, LogEntry, Result, local_time, undo::Change};
use uuid::Uuid;

use crate::{
    editor::SqlEditor,
    keys::bind,
    language::{counted, message, tr},
    search_list::{self, Key, search_row},
    tasks::time_taken,
    theme::{SMALL_TEXT, TEXT, code_font, dp, palette},
    widgets::{dialog_footer, icon_button, icon_label, plain, text_field},
    workspace::Workspace,
};

const LIST_HEIGHT: f32 = 400.;

actions!(statement_list, [Remove]);

pub fn bind_keys(cx: &mut App) {
    // The other key for this belongs to the search field.
    bind("shift-delete", Remove, Some("SearchList > Input"), cx);
}

/// Receives the chosen statement, after its place in what the list was made of.
pub type OnChoose = Rc<dyn Fn(usize, &str, &mut Window, &mut App)>;

/// Forgets a statement for good.
type OnRemove = Rc<dyn Fn(&str) -> Result<()>>;

/// The words around the statements.
struct Words {
    title: String,
    button: &'static str,
    /// If there are none.
    empty: &'static str,
}

struct Statement {
    sql: String,
    source: Uuid,
    engine: Engine,
    /// What the list shows next to it.
    note: String,
    /// What there is to know about the chosen one.
    about: String,
    has_failed: bool,
}

pub struct StatementList {
    statements: Vec<Statement>,
    /// Positions in `statements` of those that match the search.
    found: Vec<usize>,
    /// Position in `found`.
    selected: usize,
    search: Entity<InputState>,
    preview: Entity<SqlEditor>,
    scroll: UniformListScrollHandle,
    empty: &'static str,
    on_choose: OnChoose,
    /// If the user may take statements out of the list.
    on_remove: Option<OnRemove>,
    error: Option<String>,
    _subscription: Subscription,
}

impl StatementList {
    /// Lets the user find an old statement of a data source again.
    pub fn open_history(
        entries: Vec<HistoryEntry>,
        source: &DataSource,
        workspace: &Entity<Workspace>,
        on_choose: OnChoose,
        window: &mut Window,
        cx: &mut App,
    ) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
        let statement = |entry: HistoryEntry| Statement {
            note: ago(now.saturating_sub(entry.at)),
            sql: entry.sql,
            source: source.id,
            engine: source.engine,
            about: String::new(),
            has_failed: false,
        };
        let title = tr!("Query History of {source}", source = source.name);
        let words = Words { title, button: tr!("Insert"), empty: tr!("Nothing was run yet") };
        let statements = entries.into_iter().map(statement).collect();
        let (store, history) = (workspace.read(cx).store.clone(), source.root());
        let on_remove: OnRemove = Rc::new(move |sql| store.remove_from_history(history, sql));
        Self::open(words, statements, workspace, on_choose, Some(on_remove), window, cx);
    }

    /// Lets the user choose a statement whose rows are to be put back.
    pub fn open_changes(
        changes: &[Change],
        source: &DataSource,
        workspace: &Entity<Workspace>,
        on_choose: OnChoose,
        window: &mut Window,
        cx: &mut App,
    ) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
        let statement = |change: &Change| {
            let count = |count: usize, text: String| (count > 0).then_some(text);
            let place = [&change.database, &change.schema, &change.table].map(String::as_str);
            // In MySQL, the schema is the database.
            let mut place: Vec<&str> = place.into_iter().filter(|name| !name.is_empty()).collect();
            place.dedup();
            let place = if source.engine.is_file() { change.table.clone() } else { place.join(".") };
            let about = [
                Some(place),
                Some(local_time(UNIX_EPOCH + Duration::from_secs(change.at))),
                count(change.changed, tr!("{count} changed", count = change.changed)),
                count(change.deleted, tr!("{count} deleted", count = change.deleted)),
                change.is_undone.then(|| tr!("put back").to_owned()),
            ];
            let time = ago(now.saturating_sub(change.at));
            Statement {
                sql: change.sql.clone(),
                source: source.id,
                engine: source.engine,
                note: if change.is_undone { format!("{} · {time}", tr!("put back")) } else { time },
                about: about.into_iter().flatten().collect::<Vec<_>>().join(" · "),
                has_failed: false,
            }
        };
        let title = tr!("Undo Executed Changes of {source}", source = source.name);
        let empty = tr!("Nothing to undo");
        let words = Words { title, button: tr!("Show Rows"), empty };
        Self::open(words, changes.iter().map(statement).collect(), workspace, on_choose, None, window, cx);
    }

    /// Shows all that the app has run since it was started.
    pub fn open_log(
        entries: Vec<LogEntry>,
        workspace: &Entity<Workspace>,
        on_choose: OnChoose,
        window: &mut Window,
        cx: &mut App,
    ) {
        let statement = |entry: LogEntry| {
            let name = match &entry.asker {
                Some(asker) => format!("{asker} · {}", entry.source_name),
                None => entry.source_name.to_string(),
            };
            let mut about = vec![name.clone(), local_time(entry.started), time_taken(entry.took)];
            let has_failed = entry.ended.is_err();
            match entry.ended {
                Ok(Some(count)) => about.push(counted(count, "row")),
                Ok(None) => {}
                Err(error) => about.push(message(&error).into_owned()),
            }
            Statement {
                sql: entry.sql,
                source: entry.source,
                engine: entry.engine,
                note: name,
                about: about.join(" · "),
                has_failed,
            }
        };
        let statements = entries.into_iter().map(statement).collect();
        let words = Words { title: tr!("SQL Log").into(), button: tr!("Copy"), empty: tr!("Nothing was run yet") };
        Self::open(words, statements, workspace, on_choose, None, window, cx);
    }

    fn open(
        words: Words,
        statements: Vec<Statement>,
        workspace: &Entity<Workspace>,
        on_choose: OnChoose,
        on_remove: Option<OnRemove>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Words { title, button, empty } = words;
        let list = cx.new(|cx| {
            let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("Search")));
            let subscription = cx.subscribe_in(&search, window, |list: &mut Self, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    list.find(window, cx);
                }
            });
            let (source, engine) = statements.first().map_or((Uuid::nil(), Engine::Postgres), |s| (s.source, s.engine));
            let preview = cx.new(|cx| SqlEditor::viewer(source, engine, workspace, window, cx).wrap_lines(window, cx));
            let mut list = Self {
                statements,
                found: Vec::new(),
                selected: 0,
                search,
                preview,
                scroll: UniformListScrollHandle::new(),
                empty,
                on_choose,
                on_remove,
                error: None,
                _subscription: subscription,
            };
            list.find(window, cx);
            list
        });
        let focus = list.read(cx).search.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        let title = SharedString::from(title);
        window.open_dialog(cx, move |dialog, _, cx| {
            let (enter, click) = (list.clone(), list.clone());
            let any = list.read(cx).chosen().is_some();
            plain(dialog, dp(900.), cx)
                .title(title.clone())
                .child(list.clone())
                .on_ok(move |_, window, cx| Self::choose(&enter, window, cx))
                .footer(dialog_footer(button, any, move |window, cx| {
                    if Self::choose(&click, window, cx) {
                        window.close_dialog(cx);
                    }
                }))
        });
    }

    fn chosen(&self) -> Option<&Statement> {
        self.found.get(self.selected).map(|&index| &self.statements[index])
    }

    /// Hands over the selected statement. `false` if there is none.
    fn choose(list: &Entity<Self>, window: &mut Window, cx: &mut App) -> bool {
        let this = list.read(cx);
        let Some(&index) = this.found.get(this.selected) else { return false };
        let (sql, on_choose) = (this.statements[index].sql.clone(), this.on_choose.clone());
        on_choose(index, &sql, window, cx);
        true
    }

    fn remove(&mut self, _: &Remove, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(&index), Some(on_remove)) = (self.found.get(self.selected), &self.on_remove) else { return };
        self.error = on_remove(&self.statements[index].sql).err().map(|error| error.message);
        if self.error.is_none() {
            self.statements.remove(index);
            let place = self.selected;
            self.find(window, cx);
            // The one that comes up in its place.
            self.select(place.min(self.found.len().saturating_sub(1)), window, cx);
        }
        cx.notify();
    }

    /// Keeps the statements that have all the words.
    fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let search = self.search.read(cx).value().to_lowercase();
        let matches = |statement: &Statement| {
            let text = format!("{}\n{}", statement.sql, statement.about).to_lowercase();
            search.split_whitespace().all(|word| text.contains(word))
        };
        self.found = (0..self.statements.len()).filter(|&index| matches(&self.statements[index])).collect();
        self.select(0, window, cx);
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = index;
        let chosen = self.chosen().map(|statement| (statement.sql.clone(), statement.source, statement.engine));
        self.preview.update(cx, |preview, cx| {
            let Some((sql, source, engine)) = chosen else { return preview.set_text(String::new(), window, cx) };
            preview.set_language(source, engine, cx);
            preview.set_text(sql, window, cx);
        });
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn on_key(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        self.select(key.step(self.selected, self.found.len()), window, cx);
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let statement = &self.statements[self.found[index]];
        let line = SharedString::from(statement.sql.split_whitespace().take(30).collect::<Vec<_>>().join(" "));
        let press = cx.listener(move |list, event: &gpui_kit::ClickEvent, window, cx| {
            list.select(index, window, cx);
            if event.click_count() == 2 {
                let list = cx.entity();
                // `choose` reads this entity, which is not possible while it handles a click.
                window.defer(cx, move |window, cx| {
                    Self::choose(&list, window, cx);
                    window.close_dialog(cx);
                });
            }
        });
        search_row(index, line.clone(), index == self.selected, cx)
            .on_click(press)
            .child(div().flex_1().min_w_0().truncate().font_family(code_font(cx)).child(line))
            .when(statement.has_failed, |row| {
                row.child(Icon::new(IconName::CircleAlert).size(dp(14.)).flex_none().text_color(colors.danger))
            })
            .child(div().flex_none().text_size(SMALL_TEXT).text_color(colors.text_muted).child(statement.note.clone()))
            .into_any_element()
    }
}

impl Render for StatementList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let rows =
            cx.processor(|list, range: Range<usize>, _, cx| range.map(|index| list.row(index, cx)).collect::<Vec<_>>());
        let list = uniform_list("statements", self.found.len(), rows).track_scroll(&self.scroll).size_full();
        let empty = if self.statements.is_empty() { self.empty } else { tr!("Nothing found") };
        let empty = div().p(dp(8.)).text_color(colors.text_muted).child(empty);
        let list = div()
            .w(dp(400.))
            .h_full()
            .flex_none()
            .map(|panel| if self.found.is_empty() { panel.child(empty) } else { panel.child(list) })
            .vertical_scrollbar(&self.scroll);
        let about = self.chosen().filter(|statement| !statement.about.is_empty()).map(|statement| {
            let color = if statement.has_failed { colors.danger } else { colors.text_muted };
            div().flex_none().text_size(SMALL_TEXT).text_color(color).child(statement.about.clone())
        });
        let preview = div().flex_1().min_h_0().rounded(dp(6.)).overflow_hidden().bg(colors.surface);
        let preview = preview.child(self.preview.clone());
        let remove = self.on_remove.as_ref().map(|_| {
            let button = icon_button(IconName::Trash, tr!("Delete"), self.chosen().is_some(), cx);
            let button = button.tooltip_with_action(tr!("Delete"), &Remove, Some(search_list::CONTEXT));
            button.on_click(cx.listener(|list, _, window, cx| list.remove(&Remove, window, cx)))
        });
        let search = div().flex_1().child(text_field(&self.search).aria_label(tr!("Search")));
        let error = self.error.clone().map(|error| icon_label(IconName::CircleAlert, error, colors.danger));
        v_flex()
            .key_context(search_list::CONTEXT)
            .on_action(cx.listener(Self::on_key))
            .on_action(cx.listener(Self::remove))
            .text_size(TEXT)
            .gap(dp(8.))
            .child(h_flex().gap(dp(8.)).child(search).children(remove))
            .child(
                h_flex()
                    .items_stretch()
                    .h(dp(LIST_HEIGHT))
                    .gap(dp(8.))
                    .child(list)
                    .child(v_flex().flex_1().min_w_0().h_full().gap(dp(6.)).child(preview).children(about)),
            )
            .children(error)
    }
}

/// How long ago something happened, in the largest unit that fits.
pub fn ago(seconds: u64) -> String {
    match seconds / 60 {
        0 => tr!("just now").into(),
        minutes @ 1..60 => tr!("{minutes} min ago", minutes),
        minutes @ 60..1440 => tr!("{hours} h ago", hours = minutes / 60),
        minutes => tr!("{days} d ago", days = minutes / 1440),
    }
}
