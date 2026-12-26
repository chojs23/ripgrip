//! The folders and the order that the user has given to the data sources.
//!
//! There is no list of folders: a data source knows its own, and a folder is where the first of
//! its data sources is. So a folder without any does not exist, and nothing can point to it.

use std::collections::HashSet;

use uuid::Uuid;

use crate::DataSource;

/// What is directly in a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry<'a> {
    Source(&'a DataSource),
    /// The path of another folder.
    Folder(&'a str),
}

/// What the user takes to another place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Moved {
    Sources(Vec<Uuid>),
    /// The path of a folder, with everything in it.
    Folder(String),
}

/// Without a folder, this is the top level.
pub fn entries<'a>(sources: &'a [DataSource], folder: &str) -> Vec<Entry<'a>> {
    let mut seen = HashSet::new();
    let entry = |source: &'a DataSource| match below(&source.folder, folder)? {
        "" => Some(Entry::Source(source)),
        rest => {
            let name = rest.split('/').next().unwrap_or(rest);
            let path = &source.folder[..source.folder.len() - rest.len() + name.len()];
            seen.insert(path).then_some(Entry::Folder(path))
        }
    };
    sources.iter().filter_map(entry).collect()
}

/// The paths of all folders, in the order of the explorer.
pub fn folders(sources: &[DataSource]) -> Vec<String> {
    fn collect(sources: &[DataSource], folder: &str, all: &mut Vec<String>) {
        for entry in entries(sources, folder) {
            if let Entry::Folder(path) = entry {
                all.push(path.to_owned());
                collect(sources, path, all);
            }
        }
    }
    let mut all = Vec::new();
    collect(sources, "", &mut all);
    all
}

/// Makes a path of what the user has typed. A `/` leads into another folder.
pub fn folder_path(typed: &str) -> String {
    typed.split('/').map(str::trim).filter(|name| !name.is_empty()).collect::<Vec<_>>().join("/")
}

pub fn parent(folder: &str) -> &str {
    folder.rsplit_once('/').map_or("", |(parent, _)| parent)
}

pub fn folder_name(folder: &str) -> &str {
    folder.rsplit_once('/').map_or(folder, |(_, name)| name)
}

/// Gives a folder another path, and everything in it. An empty one dissolves it.
pub fn rename_folder(sources: &mut Vec<DataSource>, from: &str, to: &str) {
    for source in sources.iter_mut() {
        if let Some(rest) = below(&source.folder, from) {
            source.folder = folder_path(&format!("{to}/{rest}"));
        }
    }
    sort(sources);
}

/// Takes something to a folder: in front of one of its data sources, or to its end.
pub fn move_to(sources: &mut Vec<DataSource>, moved: &Moved, folder: &str, before: Option<Uuid>) {
    let is_moved = |source: &DataSource| match moved {
        Moved::Sources(ids) => ids.contains(&source.id),
        Moved::Folder(path) => below(&source.folder, path).is_some(),
    };
    let is_into_itself = matches!(moved, Moved::Folder(path) if below(folder, path).is_some());
    if is_into_itself || sources.iter().any(|source| Some(source.id) == before && is_moved(source)) {
        return;
    }
    let (mut taken, mut rest): (Vec<_>, Vec<_>) = sources.drain(..).partition(is_moved);
    for source in &mut taken {
        source.folder = match moved {
            Moved::Sources(_) => folder.to_owned(),
            Moved::Folder(path) => {
                let inner = below(&source.folder, path).unwrap_or_default();
                folder_path(&format!("{folder}/{}/{inner}", folder_name(path)))
            }
        };
    }
    let end = || rest.iter().rposition(|source| below(&source.folder, folder).is_some()).map(|last| last + 1);
    let place = rest.iter().position(|source| Some(source.id) == before).or_else(end).unwrap_or(rest.len());
    rest.splice(place..place, taken);
    *sources = rest;
    sort(sources);
}

/// Swaps something with what is above or below it in the same folder.
pub fn shift(sources: &mut [DataSource], moved: &Moved, up: bool) {
    let folder = match moved {
        Moved::Sources(ids) => sources.iter().find(|source| ids.contains(&source.id)).map(|source| &*source.folder),
        Moved::Folder(path) => Some(parent(path)),
    };
    let Some(folder) = folder.map(str::to_owned) else { return };
    let mut level = entries(sources, &folder);
    let is_moved = |entry: &Entry| match (entry, moved) {
        (Entry::Source(source), Moved::Sources(ids)) => ids.contains(&source.id),
        (Entry::Folder(path), Moved::Folder(moved)) => path == moved,
        _ => false,
    };
    let Some(place) = level.iter().position(is_moved) else { return };
    let other = if up { place.checked_sub(1) } else { Some(place + 1).filter(|next| *next < level.len()) };
    let Some(other) = other else { return };
    level.swap(place, other);
    let mut sorted = Vec::new();
    level.into_iter().for_each(|entry| collect(sources, entry, &mut sorted));
    // Nothing else changes its place, as the ones of a folder are next to each other.
    let mut sorted = sorted.into_iter();
    for source in sources.iter_mut().filter(|source| below(&source.folder, &folder).is_some()) {
        *source = sorted.next().expect("the same data sources in another order");
    }
}

/// Brings those of a folder together, as the explorer shows them.
fn sort(sources: &mut Vec<DataSource>) {
    let mut sorted = Vec::new();
    entries(sources, "").into_iter().for_each(|entry| collect(sources, entry, &mut sorted));
    *sources = sorted;
}

fn collect(sources: &[DataSource], entry: Entry, all: &mut Vec<DataSource>) {
    match entry {
        Entry::Source(source) => all.push(source.clone()),
        Entry::Folder(path) => {
            entries(sources, path).into_iter().for_each(|entry| collect(sources, entry, all));
        }
    }
}

/// What is left of a path below a folder, or `None` if it is not in there.
fn below<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    match path.strip_prefix(folder)? {
        "" => Some(""),
        rest if folder.is_empty() => Some(rest),
        rest => rest.strip_prefix('/'),
    }
}
