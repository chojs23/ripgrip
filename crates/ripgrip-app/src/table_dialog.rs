//! Creates a table, or changes one.

use gpui_kit::{
    App, Context, Div, Entity, FocusHandle, Focusable as _, Rems, ScrollHandle, SharedString, Subscription, Window,
    assets::IconName,
    component::{
        Disableable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{InputEvent, InputState},
        menu::PopupMenuItem,
        v_flex,
    },
    div,
    prelude::*,
};
use ripgrip_db::{
    ColumnInfo, DataSource, Engine, ForeignKey, Index, Table,
    design::{Design, DesignedColumn, key_type},
    structure::Object,
    template::split_list,
};

use crate::{
    change_dialog::{ChangeDialog, ChangeForm, Look},
    language::tr,
    theme::{SMALL_TEXT, code_font, dp, palette},
    widgets::{icon_button, long_menu, opens_menu, small_text, tab, text_field},
    workspace::Workspace,
};

const LIST_HEIGHT: Rems = dp(250.);

const CHECK_WIDTH: Rems = dp(60.);
const REMOVE_WIDTH: Rems = dp(28.);

/// Menus with more tables than this are slow to open and to read. Typing still works.
pub const MAX_CHOICES: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Columns,
    Indexes,
    ForeignKeys,
}

/// A line of text that the table is made from.
struct Field {
    input: Entity<InputState>,
    /// What the database has, and how the input shows it, which is without line breaks.
    original: String,
    shown: SharedString,
    _events: Subscription,
}

impl Field {
    fn new(text: &str, placeholder: &'static str, window: &mut Window, cx: &mut Context<TableForm>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(text.to_owned()));
        let events = cx.subscribe(&input, |form, input, event: &InputEvent, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::Focus => form.show_row_of(&input, cx),
            _ => {}
        });
        Self { original: text.to_owned(), shown: input.read(cx).value(), input, _events: events }
    }

    fn text(&self, cx: &App) -> String {
        let value = self.input.read(cx).value();
        if value == self.shown { self.original.clone() } else { value.trim().to_owned() }
    }

    fn optional(&self, cx: &App) -> Option<String> {
        Some(self.text(cx)).filter(|text| !text.is_empty())
    }

    fn list(&self, cx: &App) -> Vec<String> {
        split_list(&self.text(cx)).into_iter().map(str::to_owned).collect()
    }

    fn view(&self, label: impl Into<SharedString>, enabled: bool) -> Div {
        div().flex_1().min_w_0().child(text_field(&self.input).aria_label(label).disabled(!enabled))
    }
}

struct ColumnRow {
    id: usize,
    origin: Option<String>,
    /// What is not in one of the fields.
    info: ColumnInfo,
    name: Field,
    type_name: Field,
    default: Field,
    comment: Field,
}

struct IndexRow {
    id: usize,
    /// One that the table has. It can only be kept or dropped.
    existing: Option<Index>,
    name: Field,
    columns: Field,
    unique: bool,
}

struct KeyRow {
    id: usize,
    existing: Option<ForeignKey>,
    columns: Field,
    target: Field,
    target_columns: Field,
}

pub struct TableForm {
    engine: Engine,
    schema: String,
    old: Option<Table>,
    /// What the dialog has started with.
    first: Design,
    /// What SQLite keeps about the old table, or why it is not known.
    stored: Result<Object, SharedString>,
    source: DataSource,
    workspace: Entity<Workspace>,
    name: Field,
    comment: Field,
    columns: Vec<ColumnRow>,
    indexes: Vec<IndexRow>,
    keys: Vec<KeyRow>,
    section: Section,
    scroll: ScrollHandle,
    next_id: usize,
}

impl TableForm {
    /// Without `old`, this creates a table. `on_done` gets its name.
    pub fn open(
        schema: String,
        old: Option<Table>,
        source: DataSource,
        workspace: &Entity<Workspace>,
        on_done: impl Fn(String, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (title, button) = match &old {
            Some(table) => (tr!("Modify Table {name}", name = table.name), tr!("Modify")),
            None => (tr!("New Table in {schema}", schema), tr!("Create")),
        };
        let look = Look { title, button, width: dp(900.), preview_height: dp(150.) };
        let form = cx.new(|cx| Self::new(schema, old, source.clone(), workspace, window, cx));
        let weak = form.downgrade();
        let done = move |window: &mut Window, cx: &mut App| {
            if let Ok(name) = weak.read_with(cx, |form, cx| form.name.text(cx)) {
                on_done(name, window, cx);
            }
        };
        ChangeDialog::open(look, form, source, workspace, done, window, cx);
    }

    fn new(
        schema: String,
        old: Option<Table>,
        source: DataSource,
        workspace: &Entity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let engine = source.engine;
        let design = match &old {
            Some(table) => Design::of(&schema, table),
            None => {
                let identity = engine != Engine::Sqlite;
                let (name, type_name) = ("id".into(), key_type(engine).into());
                let info = ColumnInfo { name, type_name, primary_key: true, identity, ..ColumnInfo::default() };
                Design { columns: vec![DesignedColumn { origin: None, info }], ..Design::default() }
            }
        };
        let mut form = Self {
            engine,
            schema,
            old,
            first: Design::default(),
            stored: Err("".into()),
            source,
            workspace: workspace.clone(),
            name: Field::new(&design.name, "", window, cx),
            comment: Field::new(&design.comment, "", window, cx),
            columns: Vec::new(),
            indexes: Vec::new(),
            keys: Vec::new(),
            section: Section::Columns,
            scroll: ScrollHandle::new(),
            next_id: 0,
        };
        for column in design.columns {
            form.add_column(column, window, cx);
        }
        for index in design.indexes {
            form.add_index(Some(index), window, cx);
        }
        for key in design.foreign_keys {
            form.add_key(Some(key), window, cx);
        }
        if engine == Engine::Sqlite && form.old.is_some() {
            form.read_stored(cx);
        }
        form.first = form.design(cx);
        form
    }

    /// Some changes need the whole definition of the table, and the explorer only knows parts of it.
    fn read_stored(&mut self, cx: &mut Context<Self>) {
        let job = self.workspace.read(cx).backend.structure(&self.source, &self.schema);
        let name = self.old.as_ref().map(|table| table.name.clone()).unwrap_or_default();
        self.stored = Err(tr!("Reading the definition of {name}…", name).into());
        cx.spawn(async move |form, cx| {
            let stored = match job.await {
                Ok(Ok(structure)) => {
                    let table = structure.objects.into_iter().find(|object| object.name == name);
                    table.ok_or_else(|| tr!("{name} does not exist any more", name).into())
                }
                Ok(Err(error)) => Err(error.message.into()),
                // The app is about to end.
                Err(_) => return,
            };
            let _ = form.update(cx, |form, cx| {
                form.stored = stored;
                cx.notify();
            });
        })
        .detach();
    }

    fn new_id(&mut self) -> usize {
        self.next_id += 1;
        self.next_id
    }

    fn add_column(&mut self, column: DesignedColumn, window: &mut Window, cx: &mut Context<Self>) {
        let DesignedColumn { origin, info } = column;
        let mut field = |text: Option<&String>, hint| Field::new(text.map_or("", String::as_str), hint, window, cx);
        let (name, type_name) = (field(Some(&info.name), tr!("name")), field(Some(&info.type_name), tr!("type")));
        let (default, comment) = (field(info.default.as_ref(), ""), field(info.comment.as_ref(), ""));
        let id = self.new_id();
        self.columns.push(ColumnRow { id, origin, info, name, type_name, default, comment });
    }

    fn add_index(&mut self, existing: Option<Index>, window: &mut Window, cx: &mut Context<Self>) {
        let name = Field::new("", tr!("automatic name"), window, cx);
        let columns = Field::new("", tr!("columns, such as: city, name"), window, cx);
        let id = self.new_id();
        self.indexes.push(IndexRow { id, existing, name, columns, unique: false });
    }

    fn add_key(&mut self, existing: Option<ForeignKey>, window: &mut Window, cx: &mut Context<Self>) {
        let columns = Field::new("", tr!("columns"), window, cx);
        let target = Field::new("", tr!("table"), window, cx);
        let target_columns = Field::new("", tr!("its primary key"), window, cx);
        let id = self.new_id();
        self.keys.push(KeyRow { id, existing, columns, target, target_columns });
    }

    /// Adds an empty row to the list in front, ready for typing.
    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = match self.section {
            Section::Columns => {
                self.add_column(DesignedColumn::default(), window, cx);
                self.columns.last().map(|row| &row.name)
            }
            Section::Indexes => {
                self.add_index(None, window, cx);
                self.indexes.last().map(|row| &row.columns)
            }
            Section::ForeignKeys => {
                self.add_key(None, window, cx);
                self.keys.last().map(|row| &row.columns)
            }
        };
        if let Some(input) = first.map(|field| field.input.clone()) {
            input.focus_handle(cx).focus(window, cx);
            // A field this new can get the focus before it is able to tell about it.
            self.show_row_of(&input, cx);
        }
    }

    /// A new row or the Tab key can lead to a field that is out of view.
    fn show_row_of(&mut self, input: &Entity<InputState>, cx: &mut Context<Self>) {
        let has_input = |fields: &[&Field]| fields.iter().any(|field| field.input == *input);
        let row = match self.section {
            Section::Columns => (self.columns.iter())
                .position(|row| has_input(&[&row.name, &row.type_name, &row.default, &row.comment])),
            Section::Indexes => self.indexes.iter().position(|row| has_input(&[&row.name, &row.columns])),
            Section::ForeignKeys => {
                self.keys.iter().position(|row| has_input(&[&row.columns, &row.target, &row.target_columns]))
            }
        };
        if let Some(row) = row {
            self.scroll.scroll_to_item(row);
            cx.notify();
        }
    }

    /// Whether SQLite needs a new table for this.
    fn is_rebuilt(&self, design: &Design) -> bool {
        self.engine == Engine::Sqlite && self.old.as_ref().is_some_and(|old| design.needs_rebuild(old))
    }

    fn design(&self, cx: &App) -> Design {
        let columns = self.columns.iter().map(|row| DesignedColumn {
            origin: row.origin.clone(),
            info: ColumnInfo {
                name: row.name.text(cx),
                type_name: row.type_name.text(cx),
                default: row.default.optional(cx),
                comment: row.comment.optional(cx),
                ..row.info.clone()
            },
        });
        let indexes = self.indexes.iter().map(|row| {
            let new = || Index {
                name: row.name.text(cx),
                unique: row.unique,
                constraint: false,
                partial: false,
                columns: row.columns.list(cx),
            };
            row.existing.clone().unwrap_or_else(new)
        });
        let keys = self.keys.iter().map(|row| row.existing.clone().unwrap_or_else(|| self.new_key(row, cx)));
        Design {
            schema: self.schema.clone(),
            name: self.name.text(cx),
            comment: self.comment.text(cx),
            columns: columns.collect(),
            indexes: indexes.collect(),
            foreign_keys: keys.collect(),
        }
    }

    fn new_key(&self, row: &KeyRow, cx: &App) -> ForeignKey {
        let workspace = self.workspace.read(cx);
        let target = row.target.text(cx);
        let here = workspace.table(self.source.id, &self.schema, &target);
        let (schema, table) = match target.split_once('.') {
            Some((schema, table)) if here.is_none() => (schema.to_owned(), table.to_owned()),
            _ => (self.schema.clone(), target),
        };
        let mut target_columns = row.target_columns.list(cx);
        if target_columns.is_empty()
            && let Some(table) = workspace.table(self.source.id, &schema, &table)
        {
            // MySQL wants to see them.
            target_columns = table.columns.iter().filter(|c| c.primary_key).map(|c| c.name.clone()).collect();
        }
        ForeignKey {
            name: String::new(),
            columns: row.columns.list(cx),
            target_schema: schema,
            target_table: table,
            target_columns,
        }
    }

    // ------------------------------------------------------------------------
    // Rows
    // ------------------------------------------------------------------------

    fn column(&self, row: &ColumnRow, index: usize, cx: &Context<Self>) -> Div {
        let number = index + 1;
        let free = !row.info.generated;
        let has_comments = self.engine != Engine::Sqlite;
        let id = row.id;
        let check = |name: &'static str, on: bool, set: fn(&mut ColumnInfo, bool)| {
            let toggle = cx.listener(move |form, on: &bool, _, cx| {
                if let Some(row) = form.columns.iter_mut().find(|row| row.id == id) {
                    set(&mut row.info, *on);
                    cx.notify();
                }
            });
            let label = format!("{name} {number}");
            div().w(CHECK_WIDTH).flex_none().flex().justify_center().child(
                Checkbox::new((name, id)).accessibility_label(label).checked(on).disabled(!free).on_change(toggle),
            )
        };
        let is_sqlite = self.engine == Engine::Sqlite;
        // Everywhere else, a key is never NULL.
        let set_key: fn(&mut ColumnInfo, bool) = match is_sqlite {
            true => |info, on| info.primary_key = on,
            false => |info, on| (info.primary_key, info.not_null) = (on, info.not_null || on),
        };
        let types = free.then(|| choices(("types", id), tr!("Types"), common_types(self.engine), &row.type_name.input));
        h_flex()
            .gap(dp(6.))
            .child(row.name.view(tr!("Name {number}", number), true))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(dp(2.))
                    .child(row.type_name.view(tr!("Type {number}", number), free))
                    .children(types),
            )
            .child(check(tr!("Not Null"), row.info.not_null, |info, on| info.not_null = on))
            .child(check(tr!("Primary Key"), row.info.primary_key, set_key))
            .when(!is_sqlite, |line| line.child(check(tr!("Auto"), row.info.identity, |info, on| info.identity = on)))
            .child(row.default.view(tr!("Default {number}", number), free))
            .when(has_comments, |line| {
                line.child(row.comment.view(tr!("Comment {number}", number), !row.info.generated))
            })
            .child(remove_button(id, tr!("Remove Column"), cx, |form, id| form.columns.retain(|row| row.id != id)))
    }

    fn index(&self, row: &IndexRow, index: usize, cx: &Context<Self>) -> Div {
        let (id, number) = (row.id, index + 1);
        let line = h_flex().gap(dp(6.));
        let line = match &row.existing {
            Some(index) => {
                let unique = if index.unique { "unique, " } else { "" };
                line.child(existing(&index.name, format!("({unique}{})", index.columns.join(", ")), cx))
            }
            None => {
                let toggle = cx.listener(move |form, on: &bool, _, cx| {
                    if let Some(row) = form.indexes.iter_mut().find(|row| row.id == id) {
                        row.unique = *on;
                        cx.notify();
                    }
                });
                line.child(row.columns.view(tr!("Index Columns {number}", number), true))
                    .child(row.name.view(tr!("Index Name {number}", number), true))
                    .child(Checkbox::new(("unique", id)).label(tr!("Unique")).checked(row.unique).on_change(toggle))
            }
        };
        line.child(remove_button(id, tr!("Remove Index"), cx, |form, id| form.indexes.retain(|r| r.id != id)))
    }

    fn key(&self, row: &KeyRow, index: usize, cx: &Context<Self>) -> Div {
        let (id, number) = (row.id, index + 1);
        let line = h_flex().gap(dp(6.));
        let line = match &row.existing {
            Some(key) => {
                let (from, to) = (key.columns.join(", "), key.target_columns.join(", "));
                line.child(existing(&key.name, format!("({from}) → {} ({to})", key.target_table), cx))
            }
            None => {
                let catalog = self.workspace.read(cx).catalog(self.source.id);
                let schema = catalog.and_then(|catalog| catalog.schemas.iter().find(|s| s.name == self.schema));
                let tables = schema.into_iter().flat_map(|schema| &schema.tables).filter(|t| !t.kind.is_view());
                let tables: Vec<SharedString> = tables.take(MAX_CHOICES).map(|t| t.name.clone().into()).collect();
                let target = h_flex().flex_1().min_w_0().gap(dp(2.));
                line.child(row.columns.view(tr!("Key Columns {number}", number), true))
                    .child(small_text(tr!("refers to"), palette(cx).text_muted))
                    .child(target.child(row.target.view(tr!("Target Table {number}", number), true)).child(choices(
                        ("tables", id),
                        tr!("Tables"),
                        tables,
                        &row.target.input,
                    )))
                    .child(row.target_columns.view(tr!("Target Columns {number}", number), true))
            }
        };
        line.child(remove_button(id, tr!("Remove Foreign Key"), cx, |form, id| form.keys.retain(|r| r.id != id)))
    }

    fn headings(&self, cx: &App) -> Div {
        let heading = |text: &'static str| div().flex_1().min_w_0().child(text);
        let narrow = |text: &'static str| div().w(CHECK_WIDTH).flex_none().text_center().child(text);
        let is_sqlite = self.engine == Engine::Sqlite;
        h_flex()
            .gap(dp(6.))
            .px(dp(3.))
            .text_size(SMALL_TEXT)
            .text_color(palette(cx).text_muted)
            .child(heading(tr!("Name")))
            .child(heading(tr!("Type")))
            .child(narrow(tr!("Not null")))
            .child(narrow(tr!("Key")))
            .when(!is_sqlite, |line| line.child(narrow(tr!("Auto"))))
            .child(heading(tr!("Default (SQL)")))
            .when(!is_sqlite, |line| line.child(heading(tr!("Comment"))))
            .child(div().w(REMOVE_WIDTH).flex_none())
    }
}

/// Something that the table has, and that cannot be changed in place.
fn existing(name: &str, details: String, cx: &App) -> Div {
    h_flex()
        .flex_1()
        .min_w_0()
        .h(dp(30.))
        .gap(dp(8.))
        .font_family(code_font(cx))
        .child(div().flex_none().child(name.to_owned()))
        .child(div().min_w_0().truncate().text_color(palette(cx).text_muted).child(details))
}

fn remove_button(id: usize, label: &'static str, cx: &Context<TableForm>, remove: fn(&mut TableForm, usize)) -> Div {
    let on_click = cx.listener(move |form, _, _, cx| {
        remove(form, id);
        cx.notify();
    });
    let button = icon_button(IconName::X, label, true, cx).on_click(on_click);
    // The buttons of all rows have the same id, so the row has to tell them apart.
    div().w(REMOVE_WIDTH).flex_none().child(div().id(("remove", id)).child(button))
}

/// Opens a list, and puts the chosen text into the field.
pub fn choices(
    id: (&'static str, usize),
    label: &'static str,
    options: Vec<SharedString>,
    input: &Entity<InputState>,
) -> impl IntoElement {
    let input = input.clone();
    let button = Button::new(id).ghost().accessibility_label(label).icon(IconName::ChevronDown);
    opens_menu(button, move |menu, _, cx| {
        options.iter().fold(long_menu(menu, options.len(), cx), |menu, option| {
            let (input, text) = (input.clone(), option.clone());
            menu.item(PopupMenuItem::new(option.clone()).on_click(move |_, window, cx| {
                input.update(cx, |input, cx| input.set_value(text.clone(), window, cx));
            }))
        })
    })
}

fn common_types(engine: Engine) -> Vec<SharedString> {
    let types: &[&str] = match engine {
        Engine::Postgres => &[
            "integer",
            "bigint",
            "text",
            "varchar(255)",
            "boolean",
            "numeric(10,2)",
            "double precision",
            "date",
            "timestamp with time zone",
            "timestamp without time zone",
            "uuid",
            "jsonb",
            "bytea",
        ],
        Engine::Cockroach => &[
            "bigint",
            "integer",
            "text",
            "varchar(255)",
            "boolean",
            "numeric(10,2)",
            "double precision",
            "date",
            "timestamp with time zone",
            "timestamp without time zone",
            "uuid",
            "jsonb",
            "bytea",
        ],
        Engine::Redshift => &[
            "bigint",
            "integer",
            "varchar(255)",
            "varchar(max)",
            "boolean",
            "numeric(10,2)",
            "double precision",
            "date",
            "timestamp",
            "timestamptz",
            "super",
            "varbyte(1024)",
        ],
        Engine::Mysql => &[
            "int",
            "bigint",
            "varchar(255)",
            "text",
            "tinyint(1)",
            "decimal(10,2)",
            "double",
            "date",
            "datetime",
            "timestamp",
            "json",
            "char(36)",
            "blob",
        ],
        Engine::Sqlite => &["INTEGER", "TEXT", "REAL", "NUMERIC", "BLOB"],
        Engine::SqlServer => &[
            "int",
            "bigint",
            "nvarchar(255)",
            "nvarchar(max)",
            "bit",
            "decimal(10,2)",
            "float",
            "date",
            "datetime2",
            "datetimeoffset",
            "uniqueidentifier",
            "varbinary(max)",
        ],
        Engine::Redis | Engine::DynamoDb | Engine::MongoDb => &[],
    };
    types.iter().map(|name| SharedString::from(*name)).collect()
}

impl ChangeForm for TableForm {
    fn statements(&self, cx: &App) -> Result<Vec<String>, SharedString> {
        let design = self.design(cx);
        let sql = match &self.old {
            Some(old) if self.is_rebuilt(&design) => design.rebuild(old, self.stored.as_ref().map_err(Clone::clone)?),
            Some(old) => design.alter(self.engine, old),
            None => design.create(self.engine),
        };
        sql.map_err(SharedString::from)
    }

    fn has_work(&self, cx: &App) -> bool {
        self.design(cx) != self.first
    }

    fn first_field(&self, cx: &App) -> Option<FocusHandle> {
        Some(self.name.input.focus_handle(cx))
    }
}

impl Render for TableForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let has_comments = self.engine != Engine::Sqlite;
        let names = h_flex()
            .gap(dp(12.))
            .child(tr!("Name"))
            .child(self.name.view(tr!("Table Name"), true))
            .when(has_comments, |line| line.child(tr!("Comment")).child(self.comment.view(tr!("Table Comment"), true)));

        let sections = [
            (Section::Columns, tr!("Columns"), IconName::Columns3, self.columns.len()),
            (Section::Indexes, tr!("Indexes"), IconName::List, self.indexes.len()),
            (Section::ForeignKeys, tr!("Foreign Keys"), IconName::Link, self.keys.len()),
        ];
        let is_offered = |section| section != Section::Indexes || self.engine.has_indexes();
        let sections = sections.into_iter().filter(|(section, ..)| is_offered(*section));
        let tabs = sections.map(|(section, title, icon, count)| {
            let title = if count == 0 { title.to_owned() } else { format!("{title} {count}") };
            tab(title.clone().into(), icon, colors.text_muted, title.into(), self.section == section, cx).on_click(
                cx.listener(move |form, _, _, cx| {
                    form.section = section;
                    cx.notify();
                }),
            )
        });

        let rows: Vec<Div> = match self.section {
            Section::Columns => self.columns.iter().enumerate().map(|(i, row)| self.column(row, i, cx)).collect(),
            Section::Indexes => self.indexes.iter().enumerate().map(|(i, row)| self.index(row, i, cx)).collect(),
            Section::ForeignKeys => self.keys.iter().enumerate().map(|(i, row)| self.key(row, i, cx)).collect(),
        };
        let add = match self.section {
            Section::Columns => tr!("Add Column"),
            Section::Indexes => tr!("Add Index"),
            Section::ForeignKeys => tr!("Add Foreign Key"),
        };
        let add = Button::new("add").label(add).icon(IconName::Plus);
        let note = self
            .is_rebuilt(&self.design(cx))
            .then(|| small_text(tr!("All rows are copied into a new table."), colors.text_muted));

        let list = v_flex()
            .id("rows")
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(dp(3.))
            // Not a gap between them, so that the frame of a focused field stays in view as well.
            .children(rows.into_iter().map(|row| row.py(dp(3.))));
        v_flex()
            .gap(dp(10.))
            .child(names)
            .child(h_flex().gap(dp(4.)).children(tabs))
            .child(
                v_flex()
                    .h(LIST_HEIGHT)
                    .gap(dp(4.))
                    .when(self.section == Section::Columns, |list| list.child(self.headings(cx)))
                    .child(list),
            )
            .child(
                h_flex()
                    .gap(dp(12.))
                    .child(add.on_click(cx.listener(|form, _, window, cx| form.add(window, cx))))
                    .children(note),
            )
    }
}
