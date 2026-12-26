//! What the menus of the tree offer.

use gpui_kit::{
    App,
    component::menu::{PopupMenu, PopupMenuItem},
    prelude::FluentBuilder as _,
    px,
};
use rdg_db::{
    DataSource, Engine, ObjectKind, TableKind,
    change::{self, Item},
    template,
};

use super::tree::{Node, Target, ddl_of, names, open_object, opening, removal};
use crate::{
    action::{Action, DdlPlace},
    language::tr,
    workspace::Workspace,
};

pub fn new_source_menu(menu: PopupMenu, emit: impl Fn(Action, &mut App) + Clone + 'static) -> PopupMenu {
    Engine::ALL.into_iter().fold(menu.min_w(px(160.)), |menu, engine| {
        let emit = emit.clone();
        menu.item(PopupMenuItem::new(engine.label()).on_click(move |_, _, cx| emit(Action::NewSource(engine), cx)))
    })
}

pub(super) fn context_menu(
    menu: PopupMenu,
    node: &Node,
    engine: Engine,
    has_schemas: bool,
    emit: impl Fn(Action, &mut App) + Clone + 'static,
) -> PopupMenu {
    let item = |label: &'static str, action: Action| {
        let emit = emit.clone();
        PopupMenuItem::new(label).on_click(move |_, _, cx| emit(action.clone(), cx))
    };
    let beside = opening(node).map(|action| item(tr!("Open in Right Split"), Action::OpenBeside(Box::new(action))));
    let source = node.source;
    let menu = menu.min_w(px(180.));
    match &node.target {
        Target::Source => menu
            .item(item(tr!("New Query Console"), Action::NewConsole(source)))
            .item(item(tr!("Refresh"), Action::Refresh(source)))
            .when(has_schemas, |menu| menu.item(item(tr!("Choose Schemas…"), Action::ChooseSchemas(source))))
            .when(engine.has_status(), |menu| menu.item(item(tr!("Show Status"), Action::ShowStatus(source))))
            .separator()
            .item(item(tr!("Properties…"), Action::EditSource(source)))
            .item(item(tr!("Duplicate"), Action::DuplicateSource(source)))
            .item(item(tr!("Remove…"), Action::RemoveSources(vec![source])))
            .separator()
            .item(item(tr!("Copy Name"), Action::Copy(node.label.to_string()))),
        Target::Database => menu
            .item(item(tr!("New Query Console"), Action::NewConsole(source)))
            .item(item(tr!("Refresh"), Action::Refresh(source)))
            .when(has_schemas, |menu| menu.item(item(tr!("Choose Schemas…"), Action::ChooseSchemas(source))))
            .when(engine.has_status(), |menu| menu.item(item(tr!("Show Status"), Action::ShowStatus(source))))
            .separator()
            .item(item(tr!("Copy Name"), Action::Copy(node.label.to_string()))),
        Target::Keys => menu
            .item(item(tr!("Show Keys"), Action::OpenKeys(source)))
            .when_some(beside, PopupMenu::item)
            .item(item(tr!("New Query Console"), Action::NewConsole(source)))
            .item(item(tr!("Refresh"), Action::Refresh(source))),
        Target::Schema(name) => menu
            .item(item(tr!("New Query Console"), Action::NewConsole(source)))
            .item(item(tr!("Refresh"), Action::Refresh(source)))
            .when(engine.is_relational(), |menu| {
                let schema = name.clone();
                menu.item(item(
                    tr!("Show Diagram"),
                    Action::ShowDiagram { source, schema: schema.clone(), table: None },
                ))
                .item(item(tr!("Compare Structure…"), Action::CompareStructure { source, schema: schema.clone() }))
                .item(item(tr!("Dump to SQL File…"), Action::Dump { source, schema, table: None }))
            })
            .item(item(tr!("Hide Schema"), Action::HideSchema { source, schema: name.clone() }))
            .separator()
            .item(item(tr!("Copy Name"), Action::Copy(name.clone()))),
        Target::Console(console) => menu
            .item(item(tr!("Open"), Action::OpenConsole(console.clone())))
            .when_some(beside, PopupMenu::item)
            .item(item(tr!("Delete…"), Action::DeleteConsoles(vec![console.clone()]))),
        Target::Object(object) => {
            let is_table = matches!(object.kind, ObjectKind::Table(_));
            menu.when(is_table, |menu| menu.item(item(tr!("Open Data"), open_object(source, object))))
                .when_some(beside, PopupMenu::item)
                .when_some(template::call(engine, object), |menu, sql| {
                    menu.item(item(tr!("Call in Console"), Action::NewQuery { source, sql }))
                })
                .item(item(tr!("Show DDL"), Action::ShowDdl { source, object: object.clone(), column: None }))
                .map(|menu| ddl_items(menu, std::slice::from_ref(node), engine, &emit))
                .item(item(tr!("New Query Console"), Action::NewConsole(source)))
                .when(is_table && engine.is_relational(), |menu| {
                    menu.item(item(tr!("Copy Table to…"), Action::CopyTable { source, table: object.clone() }))
                })
                .when(object.kind == ObjectKind::Table(TableKind::Table) && engine.is_relational(), |menu| {
                    let (schema, table) = (object.schema.clone(), Some(object.name.clone()));
                    let diagram = Action::ShowDiagram { source, schema: schema.clone(), table: table.clone() };
                    menu.item(item(tr!("Show Diagram"), diagram))
                        .item(item(tr!("Compare Data…"), Action::CompareRows { source, table: object.clone() }))
                        .item(item(tr!("Dump to SQL File…"), Action::Dump { source, schema, table }))
                })
                .separator()
                .item(item(tr!("Copy Name"), Action::Copy(object.name.clone())))
        }
        Target::Part(_) | Target::Message => menu.item(item(tr!("Copy"), Action::Copy(node.label.to_string()))),
        Target::Folder | Target::Tables(_) => menu.item(item(tr!("Refresh"), Action::Refresh(source))),
    }
}

/// For several lines, with what makes sense for all of them.
pub(super) fn several_menu(
    menu: PopupMenu,
    nodes: &[Node],
    workspace: &Workspace,
    emit: impl Fn(Action, &mut App) + Clone + 'static,
) -> PopupMenu {
    let item = |label: &'static str, actions: Vec<Action>| {
        let emit = emit.clone();
        PopupMenuItem::new(label).on_click(move |_, _, cx| actions.iter().for_each(|action| emit(action.clone(), cx)))
    };
    let all = |action: fn(&Node) -> Option<Action>| nodes.iter().map(action).collect::<Option<Vec<_>>>();
    let refresh = all(|node| (node.target == Target::Source).then_some(Action::Refresh(node.source)));
    let removal = removal(nodes).filter(|action| match action {
        Action::Drop { source, items } => workspace.source(*source).is_some_and(|source| {
            !source.read_only && items.iter().all(|item| change::drop(source.engine, item, false).is_some())
        }),
        _ => true,
    });
    menu.min_w(px(180.))
        .when_some(all(opening), |menu, open| menu.item(item(tr!("Open"), open)))
        .when_some(refresh, |menu, refresh| menu.item(item(tr!("Refresh"), refresh)))
        .when_some(names(nodes), |menu, names| menu.item(item(tr!("Copy Names"), vec![Action::Copy(names)])))
        .when_some(workspace.source(nodes[0].source), |menu, source| ddl_items(menu, nodes, source.engine, &emit))
        .when_some(removal, |menu, removal| {
            let label = match removal {
                Action::RemoveSources(_) => tr!("Remove…"),
                Action::DeleteConsoles(_) => tr!("Delete…"),
                _ => tr!("Drop…"),
            };
            menu.separator().item(item(label, vec![removal]))
        })
}

fn ddl_items(
    menu: PopupMenu,
    nodes: &[Node],
    engine: Engine,
    emit: &(impl Fn(Action, &mut App) + Clone + 'static),
) -> PopupMenu {
    // DynamoDB describes a table with JSON, which no console can run.
    let to_console = ddl_of(nodes, DdlPlace::Console).filter(|_| engine.is_relational());
    let copy = ddl_of(nodes, DdlPlace::Clipboard);
    let items = [(tr!("DDL to Console"), to_console), (tr!("Copy DDL"), copy)];
    items.into_iter().filter_map(|(label, action)| Some((label, action?))).fold(menu, |menu, (label, action)| {
        let emit = emit.clone();
        menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| emit(action.clone(), cx)))
    })
}

/// Offers the changes that the engine has statements for.
pub(super) fn change_menu(
    menu: PopupMenu,
    node: &Node,
    DataSource { engine, database, .. }: &DataSource,
    emit: impl Fn(Action, &mut App) + Clone + 'static,
) -> PopupMenu {
    let (source, engine) = (node.source, *engine);
    if !engine.is_relational() {
        return menu;
    }
    let mut entries = Vec::new();
    let can_have_schemas = match node.target {
        Target::Database => engine == Engine::Postgres,
        // With a database in its settings, the explorer would not show another one.
        Target::Source => engine == Engine::Mysql && database.is_empty(),
        _ => false,
    };
    if can_have_schemas {
        entries.push((tr!("New Schema…"), Action::NewSchema(source)));
    }
    if let Target::Schema(schema) | Target::Tables(schema) = &node.target {
        entries.push((tr!("New Table…"), Action::EditTable { source, schema: schema.clone(), table: None }));
        entries.push((tr!("Import CSV as New Table…"), Action::ImportNew { source, schema: schema.clone() }));
    }
    if let Target::Schema(schema) = &node.target {
        entries.push((tr!("New View in Console"), Action::NewQuery { source, sql: template::view(engine, schema) }));
    }
    let schema_to_run_in = match &node.target {
        Target::Source | Target::Database => Some(None),
        Target::Schema(schema) => Some(Some(schema.clone())),
        _ => None,
    };
    entries.extend(schema_to_run_in.map(|schema| (tr!("Run SQL File…"), Action::RunFile { source, schema })));
    entries.extend(node.target.table_to_edit(source).map(|action| (tr!("Modify Table…"), action)));
    if let Some(item) = node.target.item() {
        if change::rename(engine, &item, "name").is_some() {
            entries.push((tr!("Rename…"), Action::Rename { source, item: item.clone() }));
        }
        if let Item::Object(table) = &item
            && table.kind == ObjectKind::Table(TableKind::Table)
        {
            entries.push((tr!("Import CSV…"), Action::Import { source, table: table.clone() }));
            entries.push((tr!("Truncate…"), Action::Truncate { source, table: table.clone() }));
        }
        if change::drop(engine, &item, false).is_some() {
            entries.push((tr!("Drop…"), Action::Drop { source, items: vec![item] }));
        }
    }
    let menu = menu.when(!entries.is_empty(), PopupMenu::separator);
    entries.into_iter().fold(menu, |menu, (label, action)| {
        let emit = emit.clone();
        menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| emit(action.clone(), cx)))
    })
}
