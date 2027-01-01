//! What the menus of the tree offer.

use gpui_kit::{
    App, ClickEvent, Context, Entity, SharedString, Window,
    assets::IconName,
    component::{
        ActiveTheme as _, Icon,
        input::Copy,
        menu::{PopupMenu, PopupMenuItem},
    },
    prelude::{FluentBuilder as _, *},
    px,
};
use ripgrip_db::{
    DataSource, DbObject, Engine, ObjectKind, Settings, SourceColor, TableKind,
    change::{self, Item},
    client_tools::Tool,
    grants::Securable,
    source_folders::{self, Moved, parent},
    template::{self, Statement},
};
use ripgrip_sql::format;
use uuid::Uuid;

use super::{
    Key,
    dragged::{full_names, tables},
    tree::{Node, Target, ddl_of, names, new_virtual_key, open_object, opening, removal, search_scope, usages_of},
};
use crate::{
    action::{Action, Compared, DdlPlace},
    app::{FindInData, NewConsole, Reload},
    language::{self, tr},
    logos::logo,
    place::{ObjectPlace, ObjectType, Place},
    settings,
    source_dialog::color_name,
    theme::{self, dp},
    workspace::{Part, Workspace},
};

/// An entry that does this. It shows the key that does the same with the selected lines.
fn entry(label: impl Into<SharedString>, action: Action, emit: impl Fn(Action, &mut App) + 'static) -> PopupMenuItem {
    let key: Option<Box<dyn gpui_kit::Action>> = match &action {
        Action::NewConsole(_) => Some(Box::new(NewConsole)),
        Action::Refresh(_) | Action::RefreshSchema { .. } | Action::RefreshTables { .. } => Some(Box::new(Reload)),
        Action::Disconnect(_) => Some(Box::new(Key::Disconnect)),
        Action::FindInData { .. } => Some(Box::new(FindInData)),
        Action::OpenTable { .. } | Action::OpenKeys(_) | Action::OpenConsole(_) | Action::OpenVirtualView { .. } => {
            Some(Box::new(Key::Open))
        }
        Action::OpenBeside(_) => Some(Box::new(Key::OpenBeside)),
        Action::ShowDdl { .. } => Some(Box::new(Key::ShowDdl)),
        Action::FindUsages(_) => Some(Box::new(Key::FindUsages)),
        Action::TakeDdl { to: DdlPlace::Clipboard, .. } => Some(Box::new(Key::CopyDdl)),
        Action::TakeDdl { to: DdlPlace::Console, .. } => Some(Box::new(Key::DdlToConsole)),
        Action::EditTable { table: Some(_), .. }
        | Action::Modify { .. }
        | Action::EditVirtualColumn { column: Some(_), .. }
        | Action::EditVirtualView { name: Some(_), .. } => Some(Box::new(Key::Modify)),
        Action::Rename { .. } | Action::EditSource(_) | Action::RenameSourceFolder(_) | Action::RenameConsole(_) => {
            Some(Box::new(Key::Rename))
        }
        Action::ShiftSources { up: true, .. } => Some(Box::new(Key::MoveUp)),
        Action::ShiftSources { up: false, .. } => Some(Box::new(Key::MoveDown)),
        Action::Drop { .. } | Action::RemoveSources(_) | Action::DeleteConsoles(_) | Action::RemoveVirtual { .. } => {
            Some(Box::new(Key::Drop))
        }
        Action::Copy(_) | Action::CopySources(_) => Some(Box::new(Copy)),
        _ => None,
    };
    entry_without_key(label, action, emit).when_some(key, PopupMenuItem::action)
}

fn entry_without_key(
    label: impl Into<SharedString>,
    action: Action,
    emit: impl Fn(Action, &mut App) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::new(label).on_click(move |_, _, cx| emit(action.clone(), cx))
}

pub fn new_source_menu(menu: PopupMenu, emit: impl Fn(Action, &mut App) + Clone + 'static, cx: &App) -> PopupMenu {
    let is_dark = cx.theme().is_dark();
    let (join, files, find, import) = (emit.clone(), emit.clone(), emit.clone(), emit.clone());
    Engine::ALL
        .into_iter()
        .fold(menu.min_w(px(160.)), |menu, engine| {
            let emit = emit.clone();
            let (logo, color) = logo(engine, false, is_dark);
            let item = PopupMenuItem::new(engine.label()).icon(logo.size(dp(14.)).text_color(color));
            menu.item(item.on_click(move |_, _, cx| emit(Action::NewSource(engine), cx)))
        })
        .item(
            PopupMenuItem::new(tr!("Several Data Sources"))
                .icon(Icon::new(IconName::Combine).size(dp(14.)))
                .on_click(move |_, _, cx| join(Action::NewJoiningSource, cx)),
        )
        .item(
            PopupMenuItem::new(tr!("DDL Data Source"))
                .icon(Icon::new(IconName::FolderCode).size(dp(14.)))
                .on_click(move |_, _, cx| files(Action::NewFilesSource, cx)),
        )
        .separator()
        .item(
            PopupMenuItem::new(tr!("Find in AWS Account…"))
                .on_click(move |_, _, cx| find(Action::FindInCloud(None), cx)),
        )
        .item(
            PopupMenuItem::new(tr!("Import Connections…"))
                .on_click(move |_, _, cx| import(Action::ImportConnections, cx)),
        )
        // Its key only works in the tree, and this menu also opens without one.
        .item(PopupMenuItem::new(tr!("Paste Data Source")).on_click(move |_, _, cx| emit(Action::PasteSources, cx)))
}

/// What the explorer can get.
pub(super) fn new_menu(menu: PopupMenu, emit: impl Fn(Action, &mut App) + Clone + 'static, cx: &App) -> PopupMenu {
    let folder = entry(tr!("New Folder…"), Action::NewSourceFolder, emit.clone());
    let folder = folder.icon(Icon::new(IconName::Folder).size(dp(14.)));
    new_source_menu(menu, emit, cx).separator().item(folder)
}

/// What the explorer shows.
pub(super) fn look_menu(
    menu: PopupMenu,
    workspace: Entity<Workspace>,
    emit: impl Fn(Action, &mut App) + Clone + 'static,
    now: &Settings,
) -> PopupMenu {
    type Change = fn(&mut Settings);
    let item = |label: &'static str, is_on: bool, change: Change| {
        let (workspace, emit) = (workspace.clone(), emit.clone());
        PopupMenuItem::new(label).checked(is_on).on_click(move |_, _, cx| {
            if let Err(error) = settings::change(&workspace, cx, change) {
                emit(Action::error(error.message), cx);
            }
        })
    };
    let look = &now.explorer;
    menu.item(item(tr!("Folders for Tables, Views and Routines"), look.object_folders, |settings| {
        settings.explorer.object_folders ^= true;
    }))
    .item(item(tr!("Folders for Columns, Keys and Indexes"), look.part_folders, |settings| {
        settings.explorer.part_folders ^= true;
    }))
    .item(item(tr!("Empty Folders"), look.empty_folders, |settings| settings.explorer.empty_folders ^= true))
    .item(item(tr!("Sort Columns by Name"), look.sort_columns, |settings| settings.explorer.sort_columns ^= true))
    .separator()
    .item(item(tr!("Types and Other Details"), look.details, |settings| settings.explorer.details ^= true))
    .item(item(tr!("Comments of Tables and Columns"), look.comments, |settings| settings.explorer.comments ^= true))
    .separator()
    .item(item(tr!("Show a table with a single click"), now.preview_tabs, |settings| settings.preview_tabs ^= true))
}

/// Where data sources are now, and how they look. Its menus change that.
struct Arrangement {
    moved: Moved,
    /// With those in a folder, which can be empty.
    sources: Vec<Uuid>,
    /// `None` if they have several.
    color: Option<Option<SourceColor>>,
    folder: String,
    /// All that there are.
    folders: Vec<String>,
}

impl Arrangement {
    /// `None` if these are not only data sources, or a single folder of them.
    fn of(nodes: &[Node], workspace: &Workspace) -> Option<Self> {
        let moved = match nodes {
            [Node { target: Target::SourceFolder(path), .. }] => Moved::Folder(path.clone()),
            _ => {
                let ids = nodes.iter().map(|node| (node.target == Target::Source).then_some(node.source));
                Moved::Sources(ids.collect::<Option<_>>()?)
            }
        };
        let is_in = |source: &&DataSource| match &moved {
            Moved::Sources(ids) => ids.contains(&source.id),
            Moved::Folder(path) => source.folder == *path || source.folder.starts_with(&format!("{path}/")),
        };
        let sources: Vec<&DataSource> = workspace.sources().iter().filter(is_in).collect();
        let first = sources.first().map(|source| source.color);
        let color = first.filter(|first| sources.iter().all(|source| source.color == *first));
        let folder = match &moved {
            Moved::Sources(_) => sources.first()?.folder.clone(),
            Moved::Folder(path) => parent(path).to_owned(),
        };
        let sources = sources.iter().map(|source| source.id).collect();
        Some(Self { sources, color, folder, folders: source_folders::folders(&workspace.lines()), moved })
    }

    fn items(
        self,
        menu: PopupMenu,
        emit: impl Fn(Action, &mut App) + Clone + 'static,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let Self { moved, sources, color: now, folder, folders } = self;
        let has_sources = !sources.is_empty();
        let item = move |label: String, action: Action| entry(label, action, emit.clone());
        let colored = item.clone();
        let colors = move |menu, _: &mut Window, _: &mut Context<PopupMenu>| {
            std::iter::once(None).chain(SourceColor::ALL.map(Some)).fold(menu, |menu: PopupMenu, color| {
                let action = Action::ColorSources { sources: sources.clone(), color };
                let icon = color
                    .map(|color| Icon::new(IconName::Database).size(dp(14.)).text_color(theme::source_color(color)));
                let item = colored(color_name(color).to_owned(), action).checked(now == Some(color));
                menu.item(match icon {
                    Some(icon) => item.icon(icon),
                    None => item,
                })
            })
        };
        let menu = if has_sources { menu.submenu(tr!("Color"), window, cx, colors) } else { menu };
        menu.submenu(tr!("Move"), window, cx, move |menu, _, _| {
            let is_one = !matches!(&moved, Moved::Sources(ids) if ids.len() > 1);
            let shift = |up| Action::ShiftSources { moved: moved.clone(), up };
            let to =
                |folder: &str| Action::MoveSources { moved: moved.clone(), folder: folder.to_owned(), before: None };
            let menu = menu.when(is_one, |menu| {
                menu.item(item(tr!("Up").into(), shift(true))).item(item(tr!("Down").into(), shift(false))).separator()
            });
            let menu = menu.item(item(tr!("Top Level").into(), to("")).checked(folder.is_empty()));
            let others = folders.iter().filter(|path| moved != Moved::Folder((*path).clone()));
            others
                .fold(menu, |menu, path| menu.item(item(path.clone(), to(path)).checked(*path == folder)))
                .separator()
                .item(item(tr!("New Folder…").into(), Action::MoveToNewFolder(moved.clone())))
        })
    }
}

/// Offers to write tables of one schema into files.
fn into_files(
    menu: PopupMenu,
    nodes: &[Node],
    engine: Engine,
    emit: &(impl Fn(Action, &mut App) + Clone + 'static),
) -> PopupMenu {
    let mut objects = nodes.iter().map(|node| match &node.target {
        Target::Object(object @ DbObject { kind: ObjectKind::Table(kind), .. }) => Some((node.source, object, *kind)),
        _ => None,
    });
    let Some(Some((source, first, _))) = objects.clone().next() else { return menu };
    let is_together = |(id, object, _): &(Uuid, &DbObject, TableKind)| (*id, &object.schema) == (source, &first.schema);
    if !objects.clone().all(|object| object.as_ref().is_some_and(is_together)) {
        return menu;
    }
    let has_views = objects.clone().flatten().any(|(_, _, kind)| kind != TableKind::Table);
    let tables: Vec<String> = objects.by_ref().flatten().map(|(_, object, _)| object.name.clone()).collect();
    let schema = first.schema.clone();
    let dump = Action::Dump { source, schema: schema.clone(), tables: tables.clone() };
    menu.when(!has_views && engine.has_structure(), |menu| {
        menu.item(entry(tr!("Dump to SQL File…"), dump, emit.clone()))
    })
    .item(entry(tr!("Export Data…"), Action::ExportTables { source, schema, tables }, emit.clone()))
}

/// The menu of these lines. Usually there is one.
pub(super) fn context_menu(
    menu: PopupMenu,
    nodes: &[Node],
    workspace: &Entity<Workspace>,
    emit: impl Fn(Action, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let [node] = nodes else { return several_menu(menu, nodes, workspace, emit, window, cx) };
    if workspace.read(cx).source(node.source).is_some_and(DataSource::is_written) {
        return files_menu(menu, node, workspace, emit, window, cx);
    }
    let menu = open_menu(menu, node, workspace, emit.clone(), window, cx);
    let workspace = workspace.read(cx);
    // It takes a connection to look at rights, so the password is known by then.
    let is_connected = workspace.catalog(node.source).is_some();
    let Some(source) = workspace.source(node.source) else { return menu };
    let menu = if is_connected { rights_menu(menu, node, source.engine, emit.clone()) } else { menu };
    let menu = tool_menu(menu, node, source, is_connected, emit.clone());
    if source.read_only {
        return menu;
    }
    let new = match &node.target {
        Target::Schema(schema) if source.engine.is_relational() => {
            let is_mariadb = workspace.catalog(node.source).is_some_and(|catalog| catalog.is_mariadb);
            template::new_objects(source.engine, is_mariadb, schema)
        }
        _ => Vec::new(),
    };
    let source = source.clone();
    change_menu(menu, node, &source, new, emit, window, cx)
}

/// Offers what `pg_dump` and its like can do.
fn tool_menu(
    menu: PopupMenu,
    node: &Node,
    DataSource { engine, read_only, .. }: &DataSource,
    is_connected: bool,
    emit: impl Fn(Action, &mut App) + Clone + 'static,
) -> PopupMenu {
    let Some(tool) = Tool::dump(*engine).filter(|_| is_connected) else { return menu };
    let (schema, table) = match &node.target {
        Target::Database if *engine == Engine::Postgres => (None, None),
        Target::Schema(schema) => (Some(schema.clone()), None),
        Target::Object(DbObject { schema, name, kind: ObjectKind::Table(TableKind::Table) }) => {
            (Some(schema.clone()), Some(name.clone()))
        }
        _ => return menu,
    };
    let source = node.source;
    // A backup of PostgreSQL knows its schemas itself.
    let can_restore = !read_only && table.is_none() && (schema.is_none() || *engine == Engine::Mysql);
    let restore = can_restore.then(|| Action::Restore { source, schema: schema.clone() });
    let back_up = Action::BackUp { source, schema, table };
    let item = |label: String, action: Action| entry(label, action, emit.clone());
    menu.separator()
        .item(item(tr!("Back Up with {program}…", program = tool.name()), back_up))
        .when_some(restore, |menu, restore| menu.item(item(tr!("Restore a Backup…").to_owned(), restore)))
}

/// Offers to show who may do what. With a read-only data source, that is all there is to it.
fn rights_menu(
    menu: PopupMenu,
    node: &Node,
    engine: Engine,
    emit: impl Fn(Action, &mut App) + Clone + 'static,
) -> PopupMenu {
    let source = node.source;
    let on = match &node.target {
        _ if !engine.has_users() => None,
        Target::Source if engine == Engine::Mysql => Some(Securable::Server),
        Target::Database if engine.has_databases() => Some(Securable::Database(node.label.to_string())),
        Target::Schema(schema) => Some(Securable::Schema(schema.clone())),
        Target::Object(object) if !matches!(object.kind, ObjectKind::Other { .. }) => {
            Some(Securable::Object(object.clone()))
        }
        _ => None,
    };
    let has_roles = engine.has_users() && matches!(node.target, Target::Source | Target::Database);
    let roles = has_roles.then_some((tr!("Users and Roles…"), Action::ShowRoles(source)));
    let grants = on.map(|on| (tr!("Permissions…"), Action::ShowGrants { source, on }));
    let menu = menu.when(roles.is_some() || grants.is_some(), PopupMenu::separator);
    roles.into_iter().chain(grants).fold(menu, |menu, (label, action)| menu.item(entry(label, action, emit.clone())))
}

/// Offers everything that leaves the database as it is.
fn open_menu(
    menu: PopupMenu,
    node: &Node,
    workspace: &Entity<Workspace>,
    emit: impl Fn(Action, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let known = workspace.read(cx);
    let engine = known.source(node.source).map_or(Engine::Sqlite, |source| source.engine);
    let joins = known.source(node.source).is_some_and(|source| source.joins);
    let choose = node.shown.map(|shown| {
        let label = match shown.part {
            Part::Databases => tr!("Choose Databases…"),
            Part::Schemas => tr!("Choose Schemas…"),
        };
        entry(label, Action::ChooseShown(node.source, shown.part), emit.clone())
    });
    let arrangement = Arrangement::of(std::slice::from_ref(node), known);
    let item = |label: &'static str, action: Action| entry(label, action, emit.clone());
    let full_name = copy_full_names(std::slice::from_ref(node), known, &emit);
    // The key copies something else from these lines.
    let copy_name = || entry_without_key(tr!("Copy Name"), Action::Copy(node.label.to_string()), emit.clone());
    let search = find_in_data(std::slice::from_ref(node), engine).filter(|_| !joins);
    let beside = opening(node).map(|action| item(tr!("Open in Right Split"), Action::OpenBeside(Box::new(action))));
    let virtual_key = virtual_key(std::slice::from_ref(node), engine);
    let compare = compare_structure(std::slice::from_ref(node), known);
    let usages = usages_of(node, engine);
    let source = node.source;
    let root = known.source(source).map_or(source, DataSource::root);
    let is_connected = known.backend.is_connected(root);
    let disconnect = item(tr!("Disconnect"), Action::Disconnect(vec![root])).disabled(!is_connected);
    let menu = menu.min_w(px(180.));
    let arrange = |menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>| match arrangement {
        Some(arrangement) => arrangement.items(menu, emit.clone(), window, cx),
        None => menu,
    };
    match &node.target {
        Target::SourceFolder(path) => {
            let new = emit.clone();
            let menu = menu
                .submenu(tr!("New Data Source"), window, cx, move |menu, _, cx| new_source_menu(menu, new.clone(), cx))
                .item(item(tr!("New Folder…"), Action::NewSourceFolder))
                .separator();
            arrange(menu, window, cx)
                .item(item(tr!("Rename…"), Action::RenameSourceFolder(path.clone())))
                .item(item(tr!("Dissolve Folder"), Action::DissolveSourceFolder(path.clone())))
                .separator()
                .item(item(tr!("Copy Name"), Action::Copy(node.label.to_string())))
        }
        Target::Source => menu
            .item(item(tr!("New Query Console"), Action::NewConsole(source)))
            .when(!joins, |menu| menu.item(item(tr!("Refresh"), Action::Refresh(source))))
            .item(disconnect)
            .when_some(choose, PopupMenu::item)
            .when(!joins, |menu| menu.item(item(tr!("Show Status"), Action::ShowStatus(source))))
            .when(!joins && engine.can_check_up(), |menu| {
                menu.item(item(tr!("Check Database"), Action::CheckUp(source)))
            })
            .when(!joins && engine.can_undo(), |menu| {
                menu.item(item(tr!("Undo Executed Changes…"), Action::ShowChanges(source)))
            })
            .when(engine == Engine::Redis, |menu| {
                menu.item(item(tr!("Analyze Memory"), Action::MeasureKeys(source)))
                    .item(item(tr!("Show Channels"), Action::ShowChannels(source)))
            })
            .when(engine == Engine::DynamoDb, |menu| {
                menu.item(item(tr!("Find More in This Account…"), Action::FindInCloud(Some(source))))
            })
            .when_some(search, |menu, search| menu.item(item(tr!("Find in Data…"), search)))
            .separator()
            .item(item(tr!("Properties…"), Action::EditSource(source)))
            .item(item(tr!("Copy"), Action::CopySources(vec![source])))
            .item(item(tr!("Duplicate"), Action::DuplicateSource(source)))
            .map(|menu| arrange(menu, window, cx))
            .item(item(tr!("Remove…"), Action::RemoveSources(vec![source])))
            .separator()
            .item(copy_name()),
        Target::Database => menu
            .item(item(tr!("New Query Console"), Action::NewConsole(source)))
            .item(item(tr!("Refresh"), Action::Refresh(source)))
            .item(disconnect)
            .when_some(choose, PopupMenu::item)
            .item(item(tr!("Show Status"), Action::ShowStatus(source)))
            .when(engine.can_check_up(), |menu| menu.item(item(tr!("Check Database"), Action::CheckUp(source))))
            .when_some(search, |menu, search| menu.item(item(tr!("Find in Data…"), search)))
            .separator()
            .item(item(tr!("Copy Name"), Action::Copy(node.label.to_string()))),
        Target::Keys => menu
            .item(item(tr!("Show Keys"), Action::OpenKeys(source)))
            .when_some(beside, PopupMenu::item)
            .item(item(tr!("Analyze Memory"), Action::MeasureKeys(source)))
            .item(item(tr!("New Query Console"), Action::NewConsole(source)))
            .item(item(tr!("Refresh"), Action::Refresh(source))),
        Target::Schema(name) => menu
            .item(item(tr!("New Query Console"), Action::NewConsole(source)))
            .item(item(tr!("Refresh"), node.refresh()))
            .when(node.is_brief, |menu| {
                menu.item(item(tr!("Load All Columns"), Action::LoadWholeSchema { source, schema: name.clone() }))
            })
            .when_some(search, |menu, search| menu.item(item(tr!("Find in Data…"), search)))
            .when(engine.is_relational(), |menu| {
                let schema = name.clone();
                menu.item(item(tr!("Show Diagram"), Action::ShowDiagram { source, schema, table: None }))
            })
            .when(engine.has_structure(), |menu| {
                menu.item(item(
                    tr!("Dump to SQL File…"),
                    Action::Dump { source, schema: name.clone(), tables: Vec::new() },
                ))
            })
            .when(engine.has_structure() && !joins, |menu| {
                let schema = name.clone();
                menu.item(item(tr!("Dump to DDL Data Source…"), Action::DumpToFiles { source, schema }))
            })
            .item(item(tr!("Export Data…"), Action::ExportTables { source, schema: name.clone(), tables: Vec::new() }))
            .when_some(compare, |menu, compare| menu.item(item(tr!("Compare Structure…"), compare)))
            .when(!joins, |menu| {
                let add = Action::EditVirtualView { source, schema: name.clone(), name: None };
                menu.item(item(tr!("Add Virtual View…"), add))
            })
            .item(item(tr!("Hide Schema"), Action::HideSchema { source, schema: name.clone() }))
            .separator()
            .item(item(tr!("Copy Name"), Action::Copy(name.clone()))),
        Target::Console(console) => menu
            .item(item(tr!("Open"), Action::OpenConsole(console.clone())))
            .when_some(beside, PopupMenu::item)
            .item(item(tr!("Rename…"), Action::RenameConsole(console.clone())))
            .item(item(tr!("Delete…"), Action::DeleteConsoles(vec![console.clone()]))),
        Target::Object(object) => {
            let is_table = matches!(object.kind, ObjectKind::Table(_));
            let statements = statements(source, object, workspace.read(cx), cx);
            let call = template::call(engine, workspace.read(cx).catalog(source), object);
            menu.when(is_table, |menu| menu.item(item(tr!("Open Data"), open_object(source, object))))
                .when_some(beside, PopupMenu::item)
                .when_some(call, |menu, sql| menu.item(item(tr!("Call in Console"), Action::NewQuery { source, sql })))
                .when(!statements.is_empty(), |menu| {
                    let emit = emit.clone();
                    menu.submenu(tr!("New Statement"), window, cx, move |menu, _, _| {
                        statements.iter().fold(menu, |menu, (name, sql)| {
                            let action = Action::NewQuery { source, sql: sql.clone() };
                            menu.item(entry(*name, action, emit.clone()))
                        })
                    })
                })
                .item(item(tr!("Show DDL"), Action::ShowDdl { source, object: object.clone(), column: None }))
                .map(|menu| ddl_items(menu, std::slice::from_ref(node), engine, &emit))
                .when_some(usages, |menu, find| menu.item(item(tr!("Find Usages"), find)))
                .item(item(tr!("New Query Console"), Action::NewConsole(source)))
                .item(item(tr!("Refresh"), node.refresh()))
                .when_some(search, |menu, search| menu.item(item(tr!("Find in Data…"), search)))
                .when(is_table && engine.is_relational(), |menu| {
                    menu.item(item(
                        tr!("Copy Table to…"),
                        Action::CopyTables { source, tables: vec![object.clone()], to: None },
                    ))
                })
                .when(object.kind == ObjectKind::Table(TableKind::Table) && engine.is_relational(), |menu| {
                    let (schema, table) = (object.schema.clone(), Some(object.name.clone()));
                    menu.item(item(tr!("Show Diagram"), Action::ShowDiagram { source, schema, table }))
                        .item(item(tr!("Compare Data…"), Action::CompareRows { source, table: object.clone() }))
                })
                .when_some(compare, |menu, compare| menu.item(item(tr!("Compare Structure…"), compare)))
                .map(|menu| into_files(menu, std::slice::from_ref(node), engine, &emit))
                .when_some(virtual_key, |menu, add| menu.item(item(tr!("Add Virtual Foreign Key…"), add)))
                .when(is_table && engine.is_relational() && !joins, |menu| {
                    let add = Action::EditVirtualColumn { source, table: object.clone(), column: None };
                    menu.item(item(tr!("Add Virtual Column…"), add))
                })
                .separator()
                .item(item(tr!("Copy Name"), Action::Copy(object.name.clone())))
                .when_some(full_name, PopupMenu::item)
        }
        Target::Part(_) => menu
            .when_some(usages, |menu, find| menu.item(item(tr!("Find Usages"), find)))
            .when_some(virtual_key, |menu, add| menu.item(item(tr!("Add Virtual Foreign Key…"), add)))
            .item(item(tr!("Copy"), Action::Copy(node.label.to_string())))
            .when_some(full_name, PopupMenu::item),
        Target::Virtual(_) => menu
            .when_some(opening(node), |menu, open| menu.item(item(tr!("Open Data"), open)))
            .when_some(beside, PopupMenu::item)
            .when_some(node.target.to_modify(source, engine), |menu, modify| menu.item(item(tr!("Modify…"), modify)))
            .item(item(tr!("Copy"), Action::Copy(node.label.to_string())))
            .when_some(removal(std::slice::from_ref(node)), |menu, remove| menu.item(item(tr!("Remove"), remove))),
        // The key leaves messages out.
        Target::Message => {
            menu.item(entry_without_key(tr!("Copy"), Action::Copy(node.label.to_string()), emit.clone()))
        }
        Target::Folder | Target::Tables(_) => menu.item(item(tr!("Refresh"), node.refresh())),
    }
}

/// For what stands in SQL files. Nothing can run there, and it only changes in the files.
fn files_menu(
    menu: PopupMenu,
    node: &Node,
    workspace: &Entity<Workspace>,
    emit: impl Fn(Action, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let (known, source) = (workspace.read(cx), node.source);
    let nodes = std::slice::from_ref(node);
    let engine = known.source(source).map_or(Engine::Sqlite, |source| source.engine);
    let item = |label: &'static str, action: Action| entry(label, action, emit.clone());
    let compare = compare_structure(nodes, known).map(|compare| item(tr!("Compare Structure…"), compare));
    let usages = usages_of(node, engine).map(|find| item(tr!("Find Usages"), find));
    let full_name = copy_full_names(nodes, known, &emit);
    let copy_name = |name: &str| entry_without_key(tr!("Copy Name"), Action::Copy(name.to_owned()), emit.clone());
    let diagram =
        |schema: &str, table| item(tr!("Show Diagram"), Action::ShowDiagram { source, schema: schema.into(), table });
    let menu = menu.min_w(px(180.));
    match &node.target {
        Target::Source => {
            let choose = item(tr!("Choose Schemas…"), Action::ChooseShown(source, Part::Schemas));
            let arrangement = Arrangement::of(nodes, known);
            let menu = menu
                .item(item(tr!("Refresh"), Action::Refresh(source)))
                .when(node.shown.is_some(), |menu| menu.item(choose))
                .separator()
                .item(item(tr!("Properties…"), Action::EditSource(source)))
                .item(item(tr!("Copy"), Action::CopySources(vec![source])))
                .item(item(tr!("Duplicate"), Action::DuplicateSource(source)));
            match arrangement {
                Some(arrangement) => arrangement.items(menu, emit.clone(), window, cx),
                None => menu,
            }
            .item(item(tr!("Remove…"), Action::RemoveSources(vec![source])))
            .separator()
            .item(copy_name(&node.label))
        }
        Target::Schema(schema) => menu
            .item(item(tr!("Refresh"), node.refresh()))
            .item(diagram(schema, None))
            .when_some(compare, PopupMenu::item)
            .item(item(tr!("Hide Schema"), Action::HideSchema { source, schema: schema.clone() }))
            .separator()
            .item(copy_name(schema)),
        Target::Object(object) => {
            let is_table = object.kind == ObjectKind::Table(TableKind::Table);
            menu.item(item(tr!("Open File"), open_object(source, object)))
                .item(item(
                    tr!("Copy DDL"),
                    Action::TakeDdl { source, objects: vec![object.clone()], to: DdlPlace::Clipboard },
                ))
                .when_some(usages, PopupMenu::item)
                .when(is_table, |menu| menu.item(diagram(&object.schema, Some(object.name.clone()))))
                .when_some(compare, PopupMenu::item)
                .separator()
                .item(copy_name(&object.name))
                .when_some(full_name, PopupMenu::item)
        }
        _ => open_menu(menu, node, workspace, emit, window, cx),
    }
}

/// For several lines, with what makes sense for all of them.
fn several_menu(
    menu: PopupMenu,
    nodes: &[Node],
    workspace: &Entity<Workspace>,
    emit: impl Fn(Action, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let arrangement = Arrangement::of(nodes, workspace.read(cx));
    let sources = arrangement.as_ref().map(|arrangement| Action::CopySources(arrangement.sources.clone()));
    let item = |label: &'static str, actions: Vec<Action>| {
        let (first, emit) = (actions[0].clone(), emit.clone());
        let run = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            actions.iter().for_each(|action| emit(action.clone(), cx));
        };
        entry(label, first, |_, _| {}).on_click(run)
    };
    let are_sources = nodes.iter().all(|node| node.target == Target::Source);
    let all = |action: fn(&Node) -> Option<Action>| nodes.iter().map(action).collect::<Option<Vec<_>>>();
    let refresh = all(|node| match &node.target {
        Target::Source => Some(Action::Refresh(node.source)),
        Target::Object(DbObject { kind: ObjectKind::Table(_), .. }) => Some(node.refresh()),
        _ => None,
    });
    let disconnect = disconnection(nodes, workspace.read(cx)).filter(|_| are_sources);
    let is_connected = nodes.iter().any(|node| workspace.read(cx).backend.is_connected(node.source));
    let removal = removal(nodes).filter(|action| match action {
        Action::Drop { source, items } => workspace.read(cx).source(*source).is_some_and(|source| {
            !source.read_only && items.iter().all(|item| change::drop(source.engine, item, false).is_some())
        }),
        _ => true,
    });
    let engine =
        workspace.read(cx).source(nodes[0].source).filter(|source| !source.is_written()).map(|source| source.engine);
    let full_names = copy_full_names(nodes, workspace.read(cx), &emit);
    let compare = compare_structure(nodes, workspace.read(cx));
    let tables = tables(nodes).filter(|_| engine.is_some());
    let copy = tables.clone().filter(|_| engine.is_some_and(Engine::is_relational));
    let copy = copy.map(|tables| Action::CopyTables { source: nodes[0].source, tables, to: None });
    let is_read_only = workspace.read(cx).source(nodes[0].source).is_none_or(|source| source.read_only);
    let is_plain = |tables: &Vec<DbObject>| {
        tables.iter().all(|table| table.kind == ObjectKind::Table(TableKind::Table)) && !is_read_only
    };
    let truncate = tables.filter(is_plain).map(|tables| Action::Truncate { source: nodes[0].source, tables });
    menu.min_w(px(180.))
        .when_some(all(opening), |menu, open| menu.item(item(tr!("Open"), open)))
        .when_some(refresh, |menu, refresh| menu.item(item(tr!("Refresh"), refresh)))
        .when_some(disconnect, |menu, disconnect| {
            menu.item(item(tr!("Disconnect"), vec![disconnect]).disabled(!is_connected))
        })
        .when_some(sources, |menu, copy| menu.item(item(tr!("Copy"), vec![copy])))
        .when_some(names(nodes), |menu, names| {
            let copy = Action::Copy(names);
            menu.item(match are_sources {
                // The key copies all of them, and not only their names.
                true => entry_without_key(tr!("Copy Names"), copy, emit.clone()),
                false => item(tr!("Copy Names"), vec![copy]),
            })
        })
        .when_some(full_names, PopupMenu::item)
        .when_some(engine, |menu, engine| ddl_items(menu, nodes, engine, &emit))
        .when_some(engine.and_then(|engine| find_in_data(nodes, engine)), |menu, search| {
            menu.item(item(tr!("Find in Data…"), vec![search]))
        })
        .when_some(copy, |menu, copy| menu.item(item(tr!("Copy Tables to…"), vec![copy])))
        .when_some(compare, |menu, compare| menu.item(item(tr!("Compare Structure…"), vec![compare])))
        .when_some(engine, |menu, engine| into_files(menu, nodes, engine, &emit))
        .when_some(engine.and_then(|engine| virtual_key(nodes, engine)), |menu, add| {
            menu.item(item(tr!("Add Virtual Foreign Key…"), vec![add]))
        })
        .when_some(arrangement, |menu, arrangement| arrangement.items(menu.separator(), emit.clone(), window, cx))
        .when_some(removal, |menu, removal| {
            let label = match removal {
                Action::RemoveSources(_) => tr!("Remove…"),
                Action::RemoveVirtual { .. } => tr!("Remove"),
                Action::DeleteConsoles(_) => tr!("Delete…"),
                _ => tr!("Drop…"),
            };
            menu.separator()
                .when_some(truncate, |menu, truncate| menu.item(item(tr!("Truncate…"), vec![truncate])))
                .item(item(label, vec![removal]))
        })
}

fn copy_full_names(
    nodes: &[Node],
    known: &Workspace,
    emit: &(impl Fn(Action, &mut App) + Clone + 'static),
) -> Option<PopupMenuItem> {
    let label = if nodes.len() == 1 { tr!("Copy Full Name") } else { tr!("Copy Full Names") };
    let copy = entry_without_key(label, Action::Copy(full_names(nodes, known)?), emit.clone());
    Some(copy.action(Box::new(Key::CopyFullName)))
}

/// Ends the sessions of the data sources that these lines belong to.
pub(super) fn disconnection(nodes: &[Node], workspace: &Workspace) -> Option<Action> {
    let mut sources: Vec<_> = nodes.iter().filter_map(|node| Some(workspace.source(node.source)?.root())).collect();
    sources.sort_unstable();
    sources.dedup();
    (!sources.is_empty()).then_some(Action::Disconnect(sources))
}

/// For a schema, a table, a view or a routine, or for two of them. The other ones cannot be compared.
fn compare_structure(nodes: &[Node], workspace: &Workspace) -> Option<Action> {
    let engine = |node: &Node| workspace.source(node.source).map(|source| source.engine);
    let side = |node: &Node| {
        let (schema, object) = match &node.target {
            Target::Schema(name) => (name, None),
            Target::Object(object) => (&object.schema, Some((ObjectType::of(object)?, ObjectType::name(object)))),
            _ => return None,
        };
        let (subject, name) = object.unzip();
        Some((subject, ObjectPlace { place: Place::new(node.source, schema), name }))
    };
    let (first, second) = match nodes {
        [first] => (first, None),
        [first, second] if engine(first) == engine(second) => (first, Some(side(second)?)),
        _ => return None,
    };
    let (subject, target) = side(first).filter(|_| engine(first).is_some_and(Engine::has_structure))?;
    let is_alike = second.as_ref().is_none_or(|(other, _)| *other == subject);
    let model = second.map(|(_, model)| model);
    is_alike.then(|| Action::CompareStructure(Box::new(Compared { subject, target, model })))
}

fn find_in_data(nodes: &[Node], engine: Engine) -> Option<Action> {
    let (source, scope) = search_scope(nodes).filter(|_| engine.is_relational())?;
    Some(Action::FindInData { source, scope })
}

/// The others do not say which column of a table a value comes from, so nothing could be followed.
fn virtual_key(nodes: &[Node], engine: Engine) -> Option<Action> {
    new_virtual_key(nodes).filter(|_| engine.is_relational())
}

/// The statements that a table can start with, laid out as the user likes it.
fn statements(source: Uuid, object: &DbObject, workspace: &Workspace, cx: &App) -> Vec<(&'static str, String)> {
    let table = workspace.table(source, &object.schema, &object.name).filter(|table| !table.is_brief);
    let Some((table, source)) = table.zip(workspace.source(source)) else { return Vec::new() };
    let (engine, catalog) = (source.engine, workspace.catalog(source.id));
    let write = |kind: Statement| {
        let mut sql = template::statement(engine, catalog, &object.schema, table, kind)?;
        if let Some(edit) = format(&sql, 0..0, engine.dialect(), settings::settings(cx).format) {
            sql.replace_range(edit.range, &edit.text);
        }
        Some((kind.name(engine), sql))
    };
    Statement::ALL.into_iter().filter(|_| engine != Engine::Redis).filter_map(write).collect()
}

fn ddl_items(
    menu: PopupMenu,
    nodes: &[Node],
    engine: Engine,
    emit: &(impl Fn(Action, &mut App) + Clone + 'static),
) -> PopupMenu {
    // DynamoDB describes a table with JSON, which no console can run.
    let to_console = ddl_of(nodes, DdlPlace::Console).filter(|_| engine != Engine::DynamoDb);
    let copy = ddl_of(nodes, DdlPlace::Clipboard);
    let items = [(tr!("DDL to Console"), to_console), (tr!("Copy DDL"), copy)];
    items
        .into_iter()
        .filter_map(|(label, action)| Some((label, action?)))
        .fold(menu, |menu, (label, action)| menu.item(entry(label, action, emit.clone())))
}

/// Offers the changes that the engine has statements for.
fn change_menu(
    menu: PopupMenu,
    node: &Node,
    DataSource { engine, database, .. }: &DataSource,
    new: Vec<(&'static str, String)>,
    emit: impl Fn(Action, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let (source, engine) = (node.source, *engine);
    let is_relational = engine.is_relational();
    if !is_relational && engine != Engine::MongoDb {
        return menu;
    }
    let mut entries = Vec::new();
    let can_have_schemas = match node.target {
        Target::Database => engine.has_databases(),
        // With a database in its settings, the explorer would not show another one.
        Target::Source => matches!(engine, Engine::Mysql | Engine::ClickHouse) && database.is_empty(),
        _ => false,
    };
    if can_have_schemas {
        entries.push((tr!("New Schema…"), Action::NewSchema(source)));
    }
    if let Target::Schema(schema) | Target::Tables(schema) = &node.target
        && is_relational
    {
        entries.push((tr!("New Table…"), Action::EditTable { source, schema: schema.clone(), table: None }));
        entries.push((tr!("Import File as New Table…"), Action::ImportNew { source, schema: schema.clone() }));
    }
    if engine == Engine::MongoDb {
        let in_console = |sql| Action::NewQuery { source, sql };
        match &node.target {
            Target::Schema(schema) | Target::Tables(schema) => {
                entries.push((tr!("New Collection in Console"), in_console(template::collection(schema))));
                entries.push((tr!("Import File…"), Action::ImportNew { source, schema: schema.clone() }));
            }
            // A database starts with its first collection.
            Target::Source => {
                let name = if database.is_empty() { "new_database" } else { database };
                entries.push((tr!("New Collection in Console"), in_console(template::collection(name))));
            }
            Target::Object(table) if table.kind == ObjectKind::Table(TableKind::Table) => {
                entries.push((tr!("New Index in Console"), in_console(template::index(table))));
            }
            _ => {}
        }
    }
    if let Target::Schema(schema) = &node.target
        && engine == Engine::MongoDb
    {
        entries.push((tr!("New View in Console"), Action::NewQuery { source, sql: template::pipeline(schema) }));
    }
    if let Target::Object(table) = &node.target
        && table.kind == ObjectKind::Table(TableKind::Table)
        && let Some(sql) = template::trigger(engine, table)
    {
        entries.push((tr!("New Trigger in Console"), Action::NewQuery { source, sql }));
    }
    let others = entries.len();
    let schema_to_run_in = match &node.target {
        Target::Source | Target::Database => Some(None),
        Target::Schema(schema) => Some(Some(schema.clone())),
        _ => None,
    };
    entries.extend(
        schema_to_run_in
            .filter(|_| is_relational)
            .map(|schema| (tr!("Run SQL File…"), Action::RunFile { source, schema })),
    );
    entries.extend(node.target.to_modify(source, engine).filter(|_| is_relational).map(|action| match &action {
        Action::Modify { .. } => (tr!("Modify…"), action),
        _ => (tr!("Modify Table…"), action),
    }));
    if let Target::Object(object @ DbObject { kind: ObjectKind::Routine { .. }, .. }) = &node.target
        && engine == Engine::Postgres
    {
        entries.push((tr!("Debug…"), Action::Debug { source, object: object.clone() }));
    }
    if let Some(item) = node.target.item() {
        if change::can_rename(engine, &item) {
            entries.push((tr!("Rename…"), Action::Rename { source, item: item.clone() }));
        }
        if let Item::Object(table) = &item
            && table.kind == ObjectKind::Table(TableKind::Table)
        {
            entries.push((tr!("Import File…"), Action::Import { source, table: table.clone() }));
            if engine.has_structure() || engine == Engine::ClickHouse {
                entries.push((tr!("Generate Test Data…"), Action::GenerateData { source, table: table.clone() }));
            }
            entries.push((tr!("Truncate…"), Action::Truncate { source, tables: vec![table.clone()] }));
        }
        if change::drop(engine, &item, false).is_some() {
            entries.push((tr!("Drop…"), Action::Drop { source, items: vec![item] }));
        }
    }
    let menu = menu.when(!entries.is_empty(), PopupMenu::separator);
    let others = entries.split_off(others);
    let add = |menu, entries: Vec<(&'static str, Action)>| {
        entries.into_iter().fold(menu, |menu: PopupMenu, (label, action)| menu.item(entry(label, action, emit.clone())))
    };
    let menu = add(menu, entries).when(!new.is_empty(), |menu| {
        let emit = emit.clone();
        menu.submenu(tr!("New in Console"), window, cx, move |menu, _, _| {
            new.iter().fold(menu, |menu, (name, sql)| {
                let action = Action::NewQuery { source, sql: sql.clone() };
                menu.item(entry(language::message(name).into_owned(), action, emit.clone()))
            })
        })
    });
    add(menu, others)
}
