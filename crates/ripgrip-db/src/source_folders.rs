//! The folders and the order that the user has given to the data sources.
//!
//! A data source knows its own folder. A folder also has a [`Place`], so that it stays without any
//! data source. To change something, both become [`Line`]s: [`lines`] makes them, and [`arrange`]
//! takes them back.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::DataSource;

/// A data source, or where a folder is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// That of the data source, or the path of the folder itself.
    pub folder: String,
    pub source: Option<Uuid>,
}

/// Where a folder is among the data sources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub path: String,
    /// The number of data sources in front of it.
    pub at: usize,
}

/// What is directly in a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry<'a> {
    Source(Uuid),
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

/// The data sources and folders in the order of the explorer.
pub fn lines(sources: &[DataSource], places: &[Place]) -> Vec<Line> {
    let mut places = places.iter().peekable();
    let mut lines = Vec::new();
    let folder = |place: &Place| Line { folder: place.path.clone(), source: None };
    for (index, source) in sources.iter().enumerate() {
        lines.extend(std::iter::from_fn(|| places.next_if(|place| place.at <= index)).map(folder));
        lines.push(Line { folder: source.folder.clone(), source: Some(source.id) });
    }
    lines.extend(places.map(folder));
    lines
}

/// Gives the data sources the order and the folders of the lines, and returns where the folders are.
/// From here on, each of them has a place of its own.
pub fn arrange(sources: &mut Vec<DataSource>, lines: Vec<Line>) -> Vec<Place> {
    let mut old = std::mem::take(sources);
    let (mut places, mut seen) = (Vec::new(), HashSet::new());
    for Line { folder, source } in lines {
        let ends = folder.match_indices('/').map(|(end, _)| end).chain([folder.len()]);
        for path in ends.map(|end| &folder[..end]).filter(|path| !path.is_empty()) {
            if seen.insert(path.to_owned()) {
                places.push(Place { path: path.to_owned(), at: sources.len() });
            }
        }
        if let Some(index) = old.iter().position(|old| Some(old.id) == source) {
            sources.push(DataSource { folder, ..old.remove(index) });
        }
    }
    // Whatever has happened to the lines, no data source may get lost.
    sources.append(&mut old);
    places
}

/// Without a folder, this is the top level.
pub fn entries<'a>(lines: &'a [Line], folder: &str) -> Vec<Entry<'a>> {
    let mut seen = HashSet::new();
    let entry = |line: &'a Line| match below(&line.folder, folder)? {
        "" => line.source.map(Entry::Source),
        rest => {
            let name = rest.split('/').next().unwrap_or(rest);
            let path = &line.folder[..line.folder.len() - rest.len() + name.len()];
            seen.insert(path).then_some(Entry::Folder(path))
        }
    };
    lines.iter().filter_map(entry).collect()
}

/// The paths of all folders, in the order of the explorer.
pub fn folders(lines: &[Line]) -> Vec<String> {
    fn collect(lines: &[Line], folder: &str, all: &mut Vec<String>) {
        for entry in entries(lines, folder) {
            if let Entry::Folder(path) = entry {
                all.push(path.to_owned());
                collect(lines, path, all);
            }
        }
    }
    let mut all = Vec::new();
    collect(lines, "", &mut all);
    all
}

/// Makes a folder without data sources, unless it is there. It goes below the other folders, in
/// front of the first data source next to it.
pub fn add_folder(lines: &mut Vec<Line>, path: &str) {
    let all = folders(lines);
    if all.iter().any(|folder| folder == path) {
        return;
    }
    let mut level = parent(path);
    while !level.is_empty() && !all.iter().any(|folder| folder == level) {
        level = parent(level);
    }
    let first = entries(lines, level).into_iter().find_map(|entry| match entry {
        Entry::Source(id) => Some(id),
        Entry::Folder(_) => None,
    });
    let place = first.and_then(|id| lines.iter().position(|line| line.source == Some(id))).unwrap_or(lines.len());
    lines.insert(place, Line { folder: path.to_owned(), source: None });
    sort(lines);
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
pub fn rename_folder(lines: &mut Vec<Line>, from: &str, to: &str) {
    for line in lines.iter_mut() {
        if let Some(rest) = below(&line.folder, from) {
            line.folder = folder_path(&format!("{to}/{rest}"));
        }
    }
    sort(lines);
}

/// Takes something to a folder: in front of one of its data sources, or to its end.
pub fn move_to(lines: &mut Vec<Line>, moved: &Moved, folder: &str, before: Option<Uuid>) {
    let is_moved = |line: &Line| match moved {
        Moved::Sources(ids) => line.source.is_some_and(|id| ids.contains(&id)),
        Moved::Folder(path) => below(&line.folder, path).is_some(),
    };
    let is_before = |line: &Line| line.source.is_some() && line.source == before;
    let is_into_itself = matches!(moved, Moved::Folder(path) if below(folder, path).is_some());
    if is_into_itself || lines.iter().any(|line| is_before(line) && is_moved(line)) {
        return;
    }
    let (mut taken, mut rest): (Vec<_>, Vec<_>) = lines.drain(..).partition(is_moved);
    for line in &mut taken {
        line.folder = match moved {
            Moved::Sources(_) => folder.to_owned(),
            Moved::Folder(path) => {
                let inner = below(&line.folder, path).unwrap_or_default();
                folder_path(&format!("{folder}/{}/{inner}", folder_name(path)))
            }
        };
    }
    let end = || rest.iter().rposition(|line| below(&line.folder, folder).is_some()).map(|last| last + 1);
    let place = rest.iter().position(is_before).or_else(end).unwrap_or(rest.len());
    rest.splice(place..place, taken);
    *lines = rest;
    sort(lines);
}

/// Swaps something with what is above or below it in the same folder.
pub fn shift(lines: &mut Vec<Line>, moved: &Moved, up: bool) {
    let folder = match moved {
        Moved::Sources(ids) => {
            lines.iter().find(|line| line.source.is_some_and(|id| ids.contains(&id))).map(|line| &*line.folder)
        }
        Moved::Folder(path) => Some(parent(path)),
    };
    let Some(folder) = folder.map(str::to_owned) else { return };
    let mut level = entries(lines, &folder);
    let is_moved = |entry: &Entry| match (entry, moved) {
        (Entry::Source(id), Moved::Sources(ids)) => ids.contains(id),
        (Entry::Folder(path), Moved::Folder(moved)) => path == moved,
        _ => false,
    };
    let Some(place) = level.iter().position(is_moved) else { return };
    let other = if up { place.checked_sub(1) } else { Some(place + 1).filter(|next| *next < level.len()) };
    let Some(other) = other else { return };
    level.swap(place, other);
    let mut sorted = Vec::new();
    level.into_iter().for_each(|entry| collect(lines, entry, &mut sorted));
    // The folder itself stays in front of what is in it.
    let is_inside = |line: &Line| match below(&line.folder, &folder) {
        Some("") => line.source.is_some(),
        rest => rest.is_some(),
    };
    // Nothing else changes its place, as the ones of a folder are next to each other.
    let first = lines.iter().position(is_inside).unwrap_or(lines.len());
    lines.retain(|line| !is_inside(line));
    lines.splice(first..first, sorted);
}

/// Brings those of a folder together, as the explorer shows them.
fn sort(lines: &mut Vec<Line>) {
    let mut sorted = Vec::new();
    entries(lines, "").into_iter().for_each(|entry| collect(lines, entry, &mut sorted));
    *lines = sorted;
}

fn collect(lines: &[Line], entry: Entry, all: &mut Vec<Line>) {
    match entry {
        Entry::Source(id) => all.extend(lines.iter().find(|line| line.source == Some(id)).cloned()),
        Entry::Folder(path) => {
            all.push(Line { folder: path.to_owned(), source: None });
            entries(lines, path).into_iter().for_each(|entry| collect(lines, entry, all));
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
