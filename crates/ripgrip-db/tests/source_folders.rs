use ripgrip_db::{
    DataSource, Engine,
    source_folders::{Entry, Moved, entries, folder_name, folders, move_to, rename_folder, shift},
};

fn source(name: &str, folder: &str) -> DataSource {
    DataSource { name: name.into(), folder: folder.into(), ..DataSource::new(Engine::Sqlite) }
}

/// `a (b c (d)) e` for the tree of the explorer.
fn tree(sources: &[DataSource], folder: &str) -> String {
    let parts = entries(sources, folder).into_iter().map(|entry| match entry {
        Entry::Source(source) => source.name.clone(),
        Entry::Folder(path) => format!("{} ({})", folder_name(path), tree(sources, path)),
    });
    parts.collect::<Vec<_>>().join(" ")
}

#[test]
fn data_sources_go_to_folders_and_change_their_order() {
    let mut all: Vec<_> = ["a", "b", "c", "d"].map(|name| source(name, "")).into();
    let id = |all: &[DataSource], name: &str| all.iter().find(|source| source.name == name).unwrap().id;
    let one = |all: &[DataSource], name: &str| Moved::Sources(vec![id(all, name)]);

    let both = Moved::Sources(vec![id(&all, "b"), id(&all, "d")]);
    move_to(&mut all, &both, "prod", None);
    let moved = one(&all, "c");
    move_to(&mut all, &moved, "prod/eu", None);
    assert_eq!(tree(&all, ""), "a prod (b d eu (c))");
    assert_eq!(folders(&all), ["prod", "prod/eu"]);

    shift(&mut all, &Moved::Folder("prod".into()), true);
    let moved = one(&all, "d");
    shift(&mut all, &moved, false);
    assert_eq!(tree(&all, ""), "prod (b eu (c) d) a");

    let (moved, before) = (one(&all, "a"), id(&all, "c"));
    move_to(&mut all, &moved, "prod/eu", Some(before));
    move_to(&mut all, &Moved::Folder("prod/eu".into()), "", None);
    rename_folder(&mut all, "prod", "live");
    assert_eq!(tree(&all, ""), "live (b d) eu (a c)");

    rename_folder(&mut all, "live", "");
    assert_eq!(tree(&all, ""), "b d eu (a c)");
}
