//! Creates a table, or changes one.

mod parts;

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
    ColumnInfo, DataSource, Engine, Table,
    design::{Design, DesignedColumn, key_type},
    structure::{Details, Object},
    template::split_list,
};

use self::parts::{CheckRow, IndexRow, KeyRow};
use crate::{
    change_dialog::{ChangeDialog, ChangeForm, Look},
    language::tr,
    theme::{SMALL_TEXT, dp, palette},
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
    Checks,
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

    fn is_changed(&self, cx: &App) -> bool {
        self.input.read(cx).value() != self.shown
    }

    fn optional(&self, cx: &App) -> Option<String> {
        Some(self.text(cx)).filter(|text| !text.is_empty())
    }

    /// The names that are here, or the old ones as long as nobody has changed them.
    fn list_or(&self, old: Option<&Vec<String>>, cx: &App) -> Vec<String> {
        match old {
            Some(old) if !self.is_changed(cx) => old.clone(),
            _ => split_list(&self.text(cx)).into_iter().map(str::to_owned).collect(),
        }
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

pub struct TableForm {
    engine: Engine,
    schema: String,
    old: Option<Table>,
    /// What the dialog has started with.
    first: Design,
    /// Why the indexes, keys and checks cannot be changed yet. The explorer only knows parts of them.
    loaded: Result<(), SharedString>,
    /// The names of those that can only be kept or dropped.
    fixed: Vec<String>,
    /// What SQLite keeps about the old table.
    stored: Option<Object>,
    source: DataSource,
    workspace: Entity<Workspace>,
    name: Field,
    comment: Field,
    key_name: Field,
    columns: Vec<ColumnRow>,
    indexes: Vec<IndexRow>,
    keys: Vec<KeyRow>,
    checks: Vec<CheckRow>,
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
                let identity = engine.has_identity_columns();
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
            loaded: Ok(()),
            fixed: Vec::new(),
            stored: None,
            source,
            workspace: workspace.clone(),
            name: Field::new(&design.name, "", window, cx),
            comment: Field::new(&design.comment, "", window, cx),
            key_name: Field::new(&design.key_name, tr!("automatic name"), window, cx),
            columns: Vec::new(),
            indexes: Vec::new(),
            keys: Vec::new(),
            checks: Vec::new(),
            section: Section::Columns,
            scroll: ScrollHandle::new(),
            next_id: 0,
        };
        for column in design.columns.clone() {
            form.add_column(column, window, cx);
        }
        form.first = design;
        form.read_details(window, cx);
        form.first = form.design(cx);
        form
    }

    fn read_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(table) = self.old.clone() else { return };
        let name = table.name.clone();
        let job = self.workspace.read(cx).backend.details(&self.source, &self.schema, table);
        self.loaded = Err(tr!("Reading the definition of {name}…", name).into());
        cx.spawn_in(window, async move |form, cx| {
            // The app is about to end.
            let Ok(details) = job.await else { return };
            let _ = form.update_in(cx, |form, window, cx| {
                match details {
                    Ok(details) => form.show_details(details, window, cx),
                    Err(error) => form.loaded = Err(error.message.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show_details(&mut self, details: Details, window: &mut Window, cx: &mut Context<Self>) {
        let Details { table, fixed, stored } = details;
        let design = Design::of(&self.schema, &table);
        (self.loaded, self.fixed, self.stored, self.old) = (Ok(()), fixed, stored, Some(table));
        for index in design.indexes {
            self.add_index(Some(index), window, cx);
        }
        for key in design.foreign_keys {
            self.add_key(Some(key), window, cx);
        }
        for check in design.checks {
            self.add_check(Some(check), window, cx);
        }
        // Columns can have changed by now.
        let Design { indexes, foreign_keys, checks, .. } = self.design(cx);
        self.first = Design { indexes, foreign_keys, checks, ..self.first.clone() };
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
            Section::Checks => {
                self.add_check(None, window, cx);
                self.checks.last().map(|row| &row.condition)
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
            Section::Indexes => (self.indexes.iter())
                .position(|row| has_input(&[&row.name, &row.columns, &row.include, &row.filter, &row.comment])),
            Section::ForeignKeys => (self.keys.iter())
                .position(|row| has_input(&[&row.name, &row.columns, &row.target, &row.target_columns])),
            Section::Checks => self.checks.iter().position(|row| has_input(&[&row.name, &row.condition])),
        };
        if let Some(row) = row {
            self.scroll.scroll_to_item(row);
            cx.notify();
        }
    }

    /// Whether SQLite needs a new table for this.
    fn is_rebuilt(&self, design: &Design) -> bool {
        self.old.as_ref().is_some_and(|old| design.needs_rebuild(self.engine, old))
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
        let design = Design {
            schema: self.schema.clone(),
            name: self.name.text(cx),
            comment: self.comment.text(cx),
            columns: columns.collect(),
            key_name: self.key_name.text(cx),
            ..self.first.clone()
        };
        if self.loaded.is_err() {
            return design;
        }
        Design {
            indexes: self.indexes.iter().map(|row| self.designed_index(row, cx)).collect(),
            foreign_keys: self.keys.iter().map(|row| self.designed_key(row, cx)).collect(),
            checks: self.checks.iter().map(|row| self.designed_check(row, cx)).collect(),
            ..design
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
        // Everywhere else, a key is never NULL.
        let set_key: fn(&mut ColumnInfo, bool) = match self.engine == Engine::Sqlite {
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
            .when(self.engine.has_identity_columns(), |line| {
                line.child(check(tr!("Auto"), row.info.identity, |info, on| info.identity = on))
            })
            .child(row.default.view(tr!("Default {number}", number), free))
            .when(has_comments, |line| {
                line.child(row.comment.view(tr!("Comment {number}", number), !row.info.generated))
            })
            .child(remove_button(id, tr!("Remove Column"), cx, |form, id| form.columns.retain(|row| row.id != id)))
    }

    fn headings(&self, cx: &App) -> Div {
        let heading = |text: &'static str| div().flex_1().min_w_0().child(text);
        let narrow = |text: &'static str| div().w(CHECK_WIDTH).flex_none().text_center().child(text);
        let (has_numbers, has_comments) = (self.engine.has_identity_columns(), self.engine != Engine::Sqlite);
        h_flex()
            .gap(dp(6.))
            .px(dp(3.))
            .text_size(SMALL_TEXT)
            .text_color(palette(cx).text_muted)
            .child(heading(tr!("Name")))
            .child(heading(tr!("Type")))
            .child(narrow(tr!("Not null")))
            .child(narrow(tr!("Key")))
            .when(has_numbers, |line| line.child(narrow(tr!("Auto"))))
            .child(heading(tr!("Default (SQL)")))
            .when(has_comments, |line| line.child(heading(tr!("Comment"))))
            .child(div().w(REMOVE_WIDTH).flex_none())
    }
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
        Engine::DuckDb => &[
            "INTEGER",
            "BIGINT",
            "VARCHAR",
            "BOOLEAN",
            "DECIMAL(10,2)",
            "DOUBLE",
            "DATE",
            "TIMESTAMP",
            "TIMESTAMP WITH TIME ZONE",
            "UUID",
            "JSON",
            "VARCHAR[]",
            "BLOB",
        ],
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
        Engine::Oracle => &[
            "NUMBER",
            "NUMBER(10)",
            "NUMBER(10,2)",
            "VARCHAR2(255)",
            "NVARCHAR2(255)",
            "CHAR(1)",
            "CLOB",
            "DATE",
            "TIMESTAMP(6)",
            "TIMESTAMP(6) WITH TIME ZONE",
            "BINARY_DOUBLE",
            "RAW(16)",
            "BLOB",
        ],
        Engine::ClickHouse => &[
            "UInt64",
            "Int32",
            "String",
            "LowCardinality(String)",
            "Bool",
            "Decimal(10, 2)",
            "Float64",
            "Date",
            "DateTime",
            "DateTime64(3)",
            "UUID",
            "JSON",
            "Array(String)",
            "Map(String, String)",
        ],
        Engine::Redis | Engine::DynamoDb | Engine::MongoDb => &[],
    };
    types.iter().map(|name| SharedString::from(*name)).collect()
}

impl ChangeForm for TableForm {
    fn statements(&self, cx: &App) -> Result<Vec<String>, SharedString> {
        let design = self.design(cx);
        let sql = match &self.old {
            Some(old) if self.is_rebuilt(&design) => {
                self.loaded.clone()?;
                let stored = self.stored.as_ref();
                design.rebuild(
                    self.engine,
                    old,
                    stored.ok_or_else(|| tr!("{name} does not exist any more", name = old.name))?,
                )
            }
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
        let design = self.design(cx);
        let has_comments = self.engine != Engine::Sqlite;
        let names = h_flex()
            .gap(dp(12.))
            .child(tr!("Name"))
            .child(self.name.view(tr!("Table Name"), true))
            .when(has_comments, |line| line.child(tr!("Comment")).child(self.comment.view(tr!("Table Comment"), true)));

        let sections = [
            (Section::Columns, tr!("Columns"), IconName::Columns3, self.columns.len()),
            (Section::Indexes, tr!("Indexes"), IconName::List, design.indexes.len()),
            (Section::ForeignKeys, tr!("Foreign Keys"), IconName::Link, design.foreign_keys.len()),
            (Section::Checks, tr!("Checks"), IconName::Check, design.checks.len()),
        ];
        let is_offered = |section| match section {
            Section::Indexes => self.engine.has_indexes(),
            Section::Checks => self.engine.has_checks(),
            Section::ForeignKeys => self.engine.has_foreign_keys(),
            Section::Columns => true,
        };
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
            Section::Checks => self.checks.iter().enumerate().map(|(i, row)| self.check(row, i, cx)).collect(),
        };
        let problem = self.loaded.as_ref().err().filter(|_| self.section != Section::Columns);
        let add = match self.section {
            Section::Columns => tr!("Add Column"),
            Section::Indexes => tr!("Add Index"),
            Section::ForeignKeys => tr!("Add Foreign Key"),
            Section::Checks => tr!("Add Check"),
        };
        let add = Button::new("add").label(add).icon(IconName::Plus).disabled(problem.is_some());
        let has_key_name = self.section == Section::Columns
            && self.engine.names_primary_keys()
            && self.columns.iter().any(|row| row.info.primary_key);
        let key_name = has_key_name.then(|| {
            let field = self.key_name.view(tr!("Primary Key Name"), true);
            let label = small_text(tr!("Primary Key Name"), colors.text_muted);
            h_flex().ml_auto().w(dp(380.)).gap(dp(8.)).child(label).child(field)
        });
        let note = self
            .is_rebuilt(&design)
            .then(|| small_text(tr!("All rows are copied into a new table."), colors.text_muted));

        let list = v_flex()
            .id("rows")
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(dp(3.))
            // Not a gap between them, so that the frame of a focused field stays in view as well.
            .children(rows.into_iter().map(|row| row.py(dp(3.))))
            .children(problem.map(|problem| small_text(problem.clone(), colors.text_muted)));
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
                    .children(note)
                    .children(key_name),
            )
    }
}
