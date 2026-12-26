//! Where the panels next to the tabs are.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Panel {
    Explorer,
    Files,
    Bookmarks,
    Structure,
    Output,
    Problems,
    Notifications,
}

impl Panel {
    pub const ALL: [Panel; 7] = [
        Panel::Explorer,
        Panel::Files,
        Panel::Bookmarks,
        Panel::Structure,
        Panel::Output,
        Panel::Problems,
        Panel::Notifications,
    ];

    fn usual_side(self) -> Side {
        match self {
            Panel::Explorer | Panel::Files | Panel::Bookmarks => Side::Left,
            Panel::Structure | Panel::Notifications => Side::Right,
            Panel::Output | Panel::Problems => Side::Bottom,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Side {
    Left,
    Right,
    Bottom,
}

/// Each side has room for one open panel. Another one on that side takes its place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelLayout {
    /// Only those that the user has moved.
    sides: BTreeMap<Panel, Side>,
    open: BTreeMap<Side, Panel>,
    /// The width, or the height at the bottom. Only those that the user has changed.
    sizes: BTreeMap<Side, f32>,
}

impl Default for PanelLayout {
    fn default() -> Self {
        let open = BTreeMap::from([(Side::Left, Panel::Explorer)]);
        Self { sides: BTreeMap::new(), open, sizes: BTreeMap::new() }
    }
}

impl PanelLayout {
    pub fn side(&self, panel: Panel) -> Side {
        self.sides.get(&panel).copied().unwrap_or(panel.usual_side())
    }

    pub fn open_at(&self, side: Side) -> Option<Panel> {
        self.open.get(&side).copied()
    }

    pub fn is_open(&self, panel: Panel) -> bool {
        self.open_at(self.side(panel)) == Some(panel)
    }

    pub fn open_panels(&self) -> Vec<Panel> {
        self.open.values().copied().collect()
    }

    pub fn open(&mut self, panel: Panel) {
        self.open.insert(self.side(panel), panel);
    }

    pub fn close(&mut self, panel: Panel) {
        self.open.retain(|_, open| *open != panel);
    }

    /// Moves a panel to a side, and shows it there.
    pub fn move_to(&mut self, panel: Panel, side: Side) {
        self.close(panel);
        self.sides.insert(panel, side);
        self.open(panel);
    }

    pub fn size(&self, side: Side) -> f32 {
        let usual = if side == Side::Bottom { 320. } else { 300. };
        self.sizes.get(&side).copied().unwrap_or(usual)
    }

    pub fn resize(&mut self, side: Side, size: f32) {
        self.sizes.insert(side, size);
    }
}
