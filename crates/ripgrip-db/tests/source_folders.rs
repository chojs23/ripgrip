use ripgrip_db::{
    DataSource, Engine,
    source_folders::{
        Entry, Line, Moved, add_folder, arrange, entries, folder_name, folders, lines, move_to, rename_folder, shift,
    },
};

fn source(name: &str) -> DataSource {
    DataSource { name: name.into(), ..DataSource::new(Engine::Sqlite) }
}

/// `a (b c (d)) e` for the tree of the explorer.
fn tree(sources: &[DataSource], lines: &[Line], folder: &str) -> String {
    let parts = entries(lines, folder).into_iter().map(|entry| match entry {
        Entry::Source(id) => sources.iter().find(|source| source.id == id).unwrap().name.clone(),
        Entry::Folder(path) => format!("{} ({})", folder_name(path), tree(sources, lines, path)),
    });
    parts.collect::<Vec<_>>().join(" ")
}

#[test]
fn data_sources_go_to_folders_and_change_their_order() {
    let sources = ["a", "b", "c", "d"].map(source);
    let [a, b, c, d] = sources.each_ref().map(|source| source.id);
    let one = |id| Moved::Sources(vec![id]);
    let mut all = lines(&sources, &[]);
    let tree = |all: &[Line]| tree(&sources, all, "");

    move_to(&mut all, &Moved::Sources(vec![b, d]), "prod", None);
    move_to(&mut all, &one(c), "prod/eu", None);
    assert_eq!(tree(&all), "a prod (b d eu (c))");
    assert_eq!(folders(&all), ["prod", "prod/eu"]);

    shift(&mut all, &Moved::Folder("prod".into()), true);
    shift(&mut all, &one(d), false);
    assert_eq!(tree(&all), "prod (b eu (c) d) a");

    move_to(&mut all, &one(a), "prod/eu", Some(c));
    move_to(&mut all, &Moved::Folder("prod/eu".into()), "", None);
    rename_folder(&mut all, "prod", "live");
    assert_eq!(tree(&all), "live (b d) eu (a c)");

    rename_folder(&mut all, "live", "");
    assert_eq!(tree(&all), "b d eu (a c)");
}

#[test]
fn a_folder_keeps_its_place_without_data_sources() {
    let mut sources = ["a", "b"].map(source).to_vec();
    let [a, b] = [sources[0].id, sources[1].id];
    let mut all = lines(&sources, &[]);
    for folder in ["prod", "test", "prod/eu"] {
        add_folder(&mut all, folder);
    }
    assert_eq!(tree(&sources, &all, ""), "prod (eu ()) test () a b");

    move_to(&mut all, &Moved::Sources(vec![a]), "test", None);
    shift(&mut all, &Moved::Folder("test".into()), true);
    let places = arrange(&mut sources, all);
    let mut all = lines(&sources, &places);
    assert_eq!(tree(&sources, &all, ""), "test (a) prod (eu ()) b");

    move_to(&mut all, &Moved::Sources(vec![a]), "", Some(b));
    move_to(&mut all, &Moved::Folder("prod/eu".into()), "", None);
    let places = arrange(&mut sources, all);
    assert_eq!(tree(&sources, &lines(&sources, &places), ""), "test () prod () a b eu ()");
}
