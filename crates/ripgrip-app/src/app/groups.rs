//! Where the open tabs are: in groups that share the window.

use std::{mem, time::Instant};

use gpui_kit::{App, Axis, Entity, EntityId, ScrollHandle};
use ripgrip_db::{AfterClosing, SavedGroup, SavedLayout, SavedSplit, SavedTab};

use crate::{app::tab::Tab, console::ConsoleTab, language::tr, settings::settings};

/// Which tabs to close, as seen from one of them. Pinned ones are only closed one by one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    This,
    Others,
    Left,
    Right,
    /// Those that have nothing to lose.
    Unmodified,
    All,
}

impl Which {
    pub const ALL: [Which; 6] = [Which::This, Which::Others, Which::Left, Which::Right, Which::Unmodified, Which::All];

    pub fn label(self) -> &'static str {
        match self {
            Which::This => tr!("Close"),
            Which::Others => tr!("Close Others"),
            Which::Left => tr!("Close Tabs to the Left"),
            Which::Right => tr!("Close Tabs to the Right"),
            Which::Unmodified => tr!("Close Unmodified"),
            Which::All => tr!("Close All"),
        }
    }
}

pub struct OpenTab {
    pub view: Tab,
    pub pinned: bool,
    /// Only looked at. The next tab of this kind takes its place.
    pub preview: bool,
    /// When it was in front the last time.
    pub used: Instant,
}

impl OpenTab {
    pub fn new(view: Tab) -> Self {
        Self { view, pinned: false, preview: false, used: Instant::now() }
    }

    /// Opens a tab again with what else was saved about it.
    pub fn again(view: Tab, saved: &SavedTab) -> Self {
        Self { pinned: saved.pinned, preview: saved.preview, ..Self::new(view) }
    }

    pub fn saved(&self, cx: &App) -> Option<SavedTab> {
        self.view.saved(cx).map(|saved| SavedTab { pinned: self.pinned, preview: self.preview, ..saved })
    }
}

// ----------------------------------------------------------------------------
// One group
// ----------------------------------------------------------------------------

pub type GroupId = usize;

/// Tabs in their order. One of them is in front, unless there is none.
#[derive(Default)]
pub struct Group {
    pub id: GroupId,
    /// The pinned ones come first.
    pub list: Vec<OpenTab>,
    pub active: usize,
    pub scroll: ScrollHandle,
}

impl Group {
    pub fn active(&self) -> Option<&Tab> {
        self.list.get(self.active).map(|tab| &tab.view)
    }

    pub fn position(&self, tab: EntityId) -> Option<usize> {
        self.list.iter().position(|other| other.view.id() == tab)
    }

    /// Puts a tab at this place, or as close to it as the pinned ones let it.
    pub fn insert(&mut self, index: usize, tab: OpenTab) {
        let pinned = self.pinned();
        let index = if tab.pinned { index.min(pinned) } else { index.clamp(pinned, self.list.len()) };
        if index <= self.active && !self.list.is_empty() {
            self.active += 1;
        }
        self.list.insert(index, tab);
    }

    pub fn remove(&mut self, index: usize) -> OpenTab {
        let tab = self.list.remove(index);
        if self.active > index || self.active == self.list.len() {
            self.active = self.active.saturating_sub(1);
        }
        tab
    }

    /// The tab to show when the one at this place closes.
    fn after(&self, index: usize, which: AfterClosing) -> Option<EntityId> {
        let (left, right) = (index.checked_sub(1), Some(index + 1).filter(|right| *right < self.list.len()));
        let next = match which {
            AfterClosing::Right => right.or(left),
            AfterClosing::Left => left.or(right),
            AfterClosing::UsedLast => {
                let others = (0..self.list.len()).filter(|other| *other != index);
                others.max_by_key(|other| self.list[*other].used)
            }
        };
        next.map(|next| self.list[next].view.id())
    }

    /// The tabs to close so that at most `limit` are left.
    pub fn too_many(&self, limit: usize, cx: &App) -> Vec<Tab> {
        let can_close = |(index, tab): &(usize, &OpenTab)| {
            let can_reopen = tab.view.saved(cx).is_some();
            *index != self.active
                && !tab.pinned
                && can_reopen
                && !tab.view.is_busy(cx)
                && tab.view.unsaved(cx).is_none()
        };
        let mut unused: Vec<_> = self.list.iter().enumerate().filter(can_close).map(|(_, tab)| tab).collect();
        unused.sort_by_key(|tab| tab.used);
        let count = self.list.len().saturating_sub(limit);
        unused.into_iter().take(count).map(|tab| tab.view.clone()).collect()
    }

    pub fn show(&mut self, tab: EntityId) {
        if let Some(index) = self.position(tab) {
            self.active = index;
            self.scroll.scroll_to_item(index);
        }
    }

    pub fn pinned(&self) -> usize {
        self.list.iter().filter(|tab| tab.pinned).count()
    }

    pub fn to_close(&self, which: Which, tab: EntityId, cx: &App) -> Vec<Tab> {
        let Some(index) = self.position(tab) else { return Vec::new() };
        let closes = |(other, tab): &(usize, &OpenTab)| match which {
            Which::This => *other == index,
            _ if tab.pinned => false,
            Which::Others => *other != index,
            Which::Left => *other < index,
            Which::Right => *other > index,
            Which::Unmodified => tab.view.unsaved(cx).is_none(),
            Which::All => true,
        };
        self.list.iter().enumerate().filter(closes).map(|(_, tab)| tab.view.clone()).collect()
    }

    fn to_save(&self, focused: bool, cx: &App) -> Option<SavedLayout> {
        let mut saved = SavedGroup { focused, ..SavedGroup::default() };
        for (index, tab) in self.list.iter().enumerate() {
            if let Some(tab) = tab.saved(cx) {
                if index <= self.active {
                    saved.active = saved.tabs.len();
                }
                saved.tabs.push(tab);
            }
        }
        (!saved.tabs.is_empty()).then_some(SavedLayout::Group(saved))
    }
}

// ----------------------------------------------------------------------------
// All groups
// ----------------------------------------------------------------------------

/// How the groups share the space.
///
/// A split has just two parts, and each of them can be split again. So a new group only takes
/// space from the one that it came from.
pub enum Layout {
    Group(Group),
    Split(Box<Split>),
}

pub struct Split {
    pub id: usize,
    /// Horizontal when the parts are side by side.
    pub axis: Axis,
    /// How much of the space the first part takes, from 0 to 1.
    pub share: f32,
    pub parts: [Layout; 2],
}

impl Default for Layout {
    fn default() -> Self {
        Layout::Group(Group::default())
    }
}

impl Layout {
    /// The groups from left to right and from top to bottom.
    fn groups(&self) -> Vec<&Group> {
        match self {
            Layout::Group(group) => vec![group],
            Layout::Split(split) => split.parts.iter().flat_map(Layout::groups).collect(),
        }
    }

    fn groups_mut(&mut self) -> Vec<&mut Group> {
        match self {
            Layout::Group(group) => vec![group],
            Layout::Split(split) => split.parts.iter_mut().flat_map(Layout::groups_mut).collect(),
        }
    }

    fn is_group(&self, id: GroupId) -> bool {
        matches!(self, Layout::Group(group) if group.id == id)
    }

    /// The first part of the layout, from the outside, that this is true for.
    fn find_mut(&mut self, is_wanted: &dyn Fn(&Layout) -> bool) -> Option<&mut Layout> {
        if is_wanted(self) {
            return Some(self);
        }
        match self {
            Layout::Group(_) => None,
            Layout::Split(split) => split.parts.iter_mut().find_map(|part| part.find_mut(is_wanted)),
        }
    }

    /// The space of an empty group goes to its neighbour.
    fn without_empty(self) -> Option<Layout> {
        match self {
            Layout::Group(group) => (!group.list.is_empty()).then_some(Layout::Group(group)),
            Layout::Split(split) => {
                let Split { id, axis, share, parts: [first, second] } = *split;
                match (first.without_empty(), second.without_empty()) {
                    (Some(first), Some(second)) => {
                        Some(Layout::Split(Box::new(Split { id, axis, share, parts: [first, second] })))
                    }
                    (first, second) => first.or(second),
                }
            }
        }
    }

    fn to_save(&self, focused: GroupId, cx: &App) -> Option<SavedLayout> {
        match self {
            Layout::Group(group) => group.to_save(group.id == focused, cx),
            Layout::Split(split) => {
                let [first, second] = &split.parts;
                match (first.to_save(focused, cx), second.to_save(focused, cx)) {
                    (Some(first), Some(second)) => Some(SavedLayout::Split(Box::new(SavedSplit {
                        below: split.axis == Axis::Vertical,
                        share: split.share,
                        parts: [first, second],
                    }))),
                    (first, second) => first.or(second),
                }
            }
        }
    }
}

/// How many closed tabs can be opened again.
const MAX_CLOSED: usize = 30;

/// All open tabs. There is always a group, which can be empty when it is the only one.
#[derive(Default)]
pub struct Tabs {
    pub layout: Layout,
    /// The group that the user works in.
    current: GroupId,
    last_id: usize,
    /// The closed ones with the places they had. The last one opens again first.
    closed: Vec<(GroupId, usize, SavedTab)>,
}

impl Tabs {
    pub fn groups(&self) -> Vec<&Group> {
        self.layout.groups()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Tab> {
        self.groups().into_iter().flat_map(|group| &group.list).map(|tab| &tab.view)
    }

    /// The open consoles and files. More than one tab can show the same one.
    pub fn consoles(&self, cx: &App) -> Vec<Entity<ConsoleTab>> {
        let mut consoles = Vec::new();
        for console in self.iter().filter_map(|tab| tab.console(cx)) {
            if !consoles.contains(&console) {
                consoles.push(console);
            }
        }
        consoles
    }

    pub fn list_mut(&mut self) -> impl Iterator<Item = &mut OpenTab> {
        self.layout.groups_mut().into_iter().flat_map(|group| &mut group.list)
    }

    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups().into_iter().find(|group| group.id == id)
    }

    pub fn group_mut(&mut self, id: GroupId) -> Option<&mut Group> {
        self.layout.groups_mut().into_iter().find(|group| group.id == id)
    }

    pub fn current(&self) -> &Group {
        let groups = self.groups();
        groups.iter().copied().find(|group| group.id == self.current).unwrap_or(groups[0])
    }

    pub fn current_mut(&mut self) -> &mut Group {
        let current = self.current().id;
        self.group_mut(current).expect("the current group is one of them")
    }

    pub fn enter(&mut self, group: GroupId) {
        self.current = group;
    }

    /// The tab in front in the group that the user works in.
    pub fn active(&self) -> Option<&Tab> {
        self.current().active()
    }

    pub fn active_id(&self) -> Option<EntityId> {
        self.active().map(Tab::id)
    }

    pub fn find(&self, which: impl Fn(&Tab) -> bool) -> Option<EntityId> {
        self.iter().find(|tab| which(tab)).map(Tab::id)
    }

    pub fn group_of(&self, tab: EntityId) -> Option<&Group> {
        self.groups().into_iter().find(|group| group.position(tab).is_some())
    }

    pub fn tab_mut(&mut self, tab: EntityId) -> Option<&mut OpenTab> {
        self.list_mut().find(|other| other.view.id() == tab)
    }

    /// Takes a tab out of its group. A group that is empty then stays until `settle`.
    pub fn take(&mut self, tab: EntityId) -> Option<OpenTab> {
        let group = self.group_of(tab)?.id;
        let group = self.group_mut(group)?;
        Some(group.remove(group.position(tab)?))
    }

    pub fn close(&mut self, tab: EntityId, cx: &App) {
        let Some(group) = self.group_of(tab) else { return };
        let Some(index) = group.position(tab) else { return };
        let next = group.after(index, settings(cx).after_closing).filter(|_| index == group.active);
        let group = group.id;
        if let Some(saved) = self.take(tab).and_then(|tab| tab.saved(cx)) {
            self.closed.push((group, index, saved));
        }
        if let (Some(next), Some(group)) = (next, self.group_mut(group)) {
            group.show(next);
        }
        self.remember(&[]);
    }

    /// These were closed in another window, and can be opened again in this one.
    pub fn remember(&mut self, closed: &[SavedTab]) {
        let place = self.current().id;
        self.closed.extend(closed.iter().map(|saved| (place, usize::MAX, saved.clone())));
        let too_many = self.closed.len().saturating_sub(MAX_CLOSED);
        self.closed.drain(..too_many);
    }

    pub fn change_closed(&mut self, change: impl Fn(&mut SavedTab)) {
        self.closed.iter_mut().for_each(|(_, _, saved)| change(saved));
    }

    pub fn has_closed(&self) -> bool {
        !self.closed.is_empty()
    }

    pub fn last_closed(&mut self) -> Option<(GroupId, usize, SavedTab)> {
        self.closed.pop()
    }

    // ------------------------------------------------------------------------
    // Splits
    // ------------------------------------------------------------------------

    fn new_id(&mut self) -> usize {
        self.last_id += 1;
        self.last_id
    }

    /// Makes an empty group next to another one, which gives it half of its space.
    pub fn split(&mut self, group: GroupId, axis: Axis, before: bool) -> GroupId {
        let (id, new) = (self.new_id(), self.new_id());
        if let Some(place) = self.layout.find_mut(&|part| part.is_group(group)) {
            let old = mem::take(place);
            let new = Layout::Group(Group { id: new, ..Group::default() });
            let parts = if before { [new, old] } else { [old, new] };
            *place = Layout::Split(Box::new(Split { id, axis, share: 0.5, parts }));
        }
        new
    }

    /// Removes the groups that are empty, and notes which tabs are in front.
    pub fn settle(&mut self) {
        // Where the user goes if their group is gone.
        let groups = self.groups();
        let current = groups.iter().position(|group| group.id == self.current).unwrap_or(0);
        let (before, after) = groups.split_at(current);
        let mut nearest = after.iter().chain(before.iter().rev());
        let next = nearest.find(|group| !group.list.is_empty()).map(|group| group.id);

        self.layout = mem::take(&mut self.layout).without_empty().unwrap_or_default();
        self.current = next.unwrap_or(self.groups()[0].id);
        let group = self.current_mut();
        if let Some(tab) = group.list.get_mut(group.active) {
            tab.used = Instant::now();
        }
    }

    /// The group after the current one, or before it. After the last one comes the first.
    pub fn next_group(&self, forward: bool) -> Option<GroupId> {
        let groups = self.groups();
        let current = groups.iter().position(|group| group.id == self.current().id)?;
        let step = if forward { 1 } else { groups.len() - 1 };
        let next = groups[(current + step) % groups.len()].id;
        (groups.len() > 1).then_some(next)
    }

    /// The group on the right of the current one, if they share a split.
    pub fn group_on_the_right(&mut self) -> Option<GroupId> {
        let current = self.current().id;
        let is_left_part = |part: &Layout| match part {
            Layout::Split(split) => {
                split.axis == Axis::Horizontal && split.parts[0].groups().iter().any(|group| group.id == current)
            }
            Layout::Group(_) => false,
        };
        // The innermost one has the closest neighbour.
        let mut part = &mut self.layout;
        let mut found = None;
        while let Some(Layout::Split(split)) = part.find_mut(&is_left_part) {
            let [left, right] = &mut split.parts;
            found = right.groups().first().map(|group| group.id);
            part = left;
        }
        found
    }

    /// The split that the current group is a part of.
    fn split_mut(&mut self) -> Option<&mut Layout> {
        let current = self.current().id;
        self.layout.find_mut(&move |part| match part {
            Layout::Split(split) => split.parts.iter().any(|part| part.is_group(current)),
            Layout::Group(_) => false,
        })
    }

    pub fn is_split(&self) -> bool {
        matches!(self.layout, Layout::Split(_))
    }

    pub fn turn_split(&mut self) {
        if let Some(Layout::Split(split)) = self.split_mut() {
            split.axis = split.axis.invert();
        }
    }

    pub fn resize(&mut self, id: usize, share: f32) {
        let split = self.layout.find_mut(&|part| matches!(part, Layout::Split(split) if split.id == id));
        if let Some(Layout::Split(split)) = split {
            split.share = share.clamp(0.1, 0.9);
        }
    }

    /// Puts the tabs of a split into one group, or those of all splits.
    pub fn join(&mut self, all: bool) {
        let Some(active) = self.active_id() else { return };
        let current = self.current().id;
        let place = if all { Some(&mut self.layout) } else { self.split_mut() };
        let Some(place) = place else { return };
        let mut joined = Group { id: current, ..Group::default() };
        for group in place.groups_mut() {
            for tab in group.list.drain(..) {
                joined.insert(joined.list.len(), tab);
            }
        }
        joined.show(active);
        *place = Layout::Group(joined);
    }

    // ------------------------------------------------------------------------
    // The file about the tabs
    // ------------------------------------------------------------------------

    pub fn to_save(&self, cx: &App) -> SavedLayout {
        self.layout.to_save(self.current().id, cx).unwrap_or_default()
    }

    /// Makes the groups that are in the file. `open` makes the tabs in them, if they still can
    /// be opened.
    pub fn restore(&mut self, saved: SavedLayout, open: &mut dyn FnMut(&SavedTab) -> Option<Tab>) {
        self.layout = self.restored(saved, open);
        self.settle();
    }

    fn restored(&mut self, saved: SavedLayout, open: &mut dyn FnMut(&SavedTab) -> Option<Tab>) -> Layout {
        match saved {
            SavedLayout::Group(saved) => {
                let mut group = Group { id: self.new_id(), ..Group::default() };
                for (index, tab) in saved.tabs.iter().enumerate() {
                    if let Some(view) = open(tab) {
                        if index <= saved.active {
                            group.active = group.list.len();
                        }
                        group.list.push(OpenTab::again(view, tab));
                    }
                }
                if saved.focused {
                    self.current = group.id;
                }
                Layout::Group(group)
            }
            SavedLayout::Split(saved) => {
                let SavedSplit { below, share, parts } = *saved;
                let axis = if below { Axis::Vertical } else { Axis::Horizontal };
                let (id, share) = (self.new_id(), share.clamp(0.1, 0.9));
                let parts = parts.map(|part| self.restored(part, open));
                Layout::Split(Box::new(Split { id, axis, share, parts }))
            }
        }
    }
}
