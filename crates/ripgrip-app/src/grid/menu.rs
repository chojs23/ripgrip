//! The menus of a cell and of a column.

use gpui_kit::{
    Context, Window,
    component::{
        menu::{PopupMenu, PopupMenuItem},
        table::TableState,
    },
    prelude::FluentBuilder as _,
};
use ripgrip_db::{ColumnLayout, status::Stop};

use super::{Grid, GridEvent, GridModel, KeyAction, cells::Cells};
use crate::{clips, language::tr};

/// With more links than this, the menu scrolls.
const MAX_LINKS: usize = 5;

impl<M: GridModel> Cells<M> {
    pub(super) fn header_menu(
        &self,
        position: usize,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let (grid, pinned) = (self.grid.clone(), position < self.pinned);
        let column = self.shown[position];
        let (name, is_filtered) = (self.model.columns()[column].name.clone(), self.model.is_filtered(column));
        let (can_hide, has_hidden) = (self.shown.len() > 1, self.hidden() > 0);
        let is_arranged = self.current_layout() != ColumnLayout::default();
        move |menu, _, _| {
            let item = |label: &'static str, change: fn(&mut Self, usize)| {
                let grid = grid.clone();
                PopupMenuItem::new(label).on_click(move |_, _, cx| {
                    let _ = grid.update(cx, |grid, cx| grid.arrange_columns(cx, |cells| change(cells, position)));
                })
            };
            let emit = |label: &'static str, event: GridEvent| {
                let grid = grid.clone();
                PopupMenuItem::new(label).on_click(move |_, _, cx| {
                    let _ = grid.update(cx, |_, cx| cx.emit(event.clone()));
                })
            };
            let (copied, selected) = (name.clone(), grid.clone());
            let copy = PopupMenuItem::new(tr!("Copy Name")).on_click(move |_, _, cx| clips::copy(copied.clone(), cx));
            let select = PopupMenuItem::new(tr!("Select Column")).on_click(move |_, window, cx| {
                let _ = selected.update(cx, |grid, cx| grid.select_column(position, window, cx));
            });
            menu.item(emit(tr!("Filter…"), GridEvent::Filter { column }))
                .when(is_filtered, |menu| menu.item(emit(tr!("Clear Filter"), GridEvent::ClearFilter { column })))
                .separator()
                .item(copy)
                .item(select)
                .separator()
                .item(item(if pinned { tr!("Unpin Column") } else { tr!("Pin Column") }, Self::toggle_pin))
                .item(item(tr!("Hide Column"), Self::hide).disabled(!can_hide))
                .item(item(tr!("Hide Other Columns"), Self::hide_others).disabled(!can_hide))
                .when(has_hidden, |menu| menu.item(item(tr!("Show All Columns"), |cells, _| cells.show_all())))
                .separator()
                .item(
                    item(tr!("Reset Columns"), |cells, _| cells.use_layout(&ColumnLayout::default()))
                        .disabled(!is_arranged),
                )
        }
    }

    pub(super) fn cell_menu(
        &self,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        let item = |label: &'static str, run: fn(&mut Grid<M>, &mut Window, &mut Context<Grid<M>>)| {
            let grid = self.grid.clone();
            PopupMenuItem::new(label).on_click(move |_, window, cx| {
                let _ = grid.update(cx, |grid, cx| run(grid, window, cx));
            })
        };
        let is_range = self.selection.is_some_and(|(first, last)| first != last);
        let menu = menu.item(item(tr!("Copy"), |grid, _, cx| grid.copy(cx))).map(|menu| match is_range {
            true => menu.item(item(tr!("Compare Cells"), |_, _, cx| cx.emit(GridEvent::Compare))),
            false => menu.item(item(tr!("Save to File…"), |_, _, cx| cx.emit(GridEvent::SaveFile))),
        });
        let Some((row, column)) = self.selection.map(|(_, (row, column))| (row, self.shown[column])) else {
            return menu;
        };
        let edit = |menu: PopupMenu| {
            let cell = self.model.can_edit(row, column);
            menu.when(cell, |menu| menu.item(item(tr!("Edit"), |grid, window, cx| grid.edit(true, window, cx))))
                .when(cell && self.model.takes_null(), |menu| {
                    menu.item(item(tr!("Set NULL"), |_, _, cx| cx.emit(GridEvent::SetNull)))
                })
                .when(cell && self.model.has_defaults(), |menu| {
                    menu.item(item(tr!("Set DEFAULT"), |_, _, cx| cx.emit(GridEvent::SetDefault)))
                })
                .when(cell, |menu| {
                    menu.item(item(tr!("Generate UUID"), |_, _, cx| cx.emit(GridEvent::SetUuid)))
                        .item(item(tr!("Load from File…"), |_, _, cx| cx.emit(GridEvent::LoadFile)))
                })
                .separator()
                .item(item(tr!("Clone Row"), |_, _, cx| cx.emit(GridEvent::CloneRow)))
                .item(item(tr!("Delete Rows"), |_, _, cx| cx.emit(GridEvent::DeleteRows)))
                .item(item(tr!("Revert Rows"), |_, _, cx| cx.emit(GridEvent::RevertRows)))
        };
        let (grid, conditions) = (self.grid.clone(), self.model.conditions(row, column));
        let filter_by = |menu: PopupMenu| {
            // The table lends its own context, which the submenu of a menu does not take.
            let conditions = PopupMenu::build(window, cx, move |menu, _, _| {
                conditions.iter().enumerate().fold(menu, |menu, (index, condition)| {
                    let grid = grid.clone();
                    menu.item(PopupMenuItem::new(short(condition)).on_click(move |_, _, cx| {
                        let _ = grid.update(cx, |_, cx| cx.emit(GridEvent::FilterBy(index)));
                    }))
                })
            });
            menu.item(PopupMenuItem::submenu(tr!("Filter by"), conditions))
        };
        let links = self.model.links(row, column);
        let follow = |menu: PopupMenu, (index, name): (usize, String)| {
            let grid = self.grid.clone();
            menu.item(PopupMenuItem::new(tr!("Go to {name}", name = short(&name))).on_click(move |_, _, cx| {
                let _ = grid.update(cx, |_, cx| cx.emit(GridEvent::Follow(index)));
            }))
        };
        let is_one = self.selected_rows().is_some_and(|rows| rows.start() == rows.end());
        let keys = |menu: PopupMenu| {
            menu.separator()
                .item(item(tr!("New Key…"), |_, _, cx| cx.emit(GridEvent::Keys(KeyAction::New))))
                .when(is_one, |menu| {
                    menu.item(item(tr!("Rename Key…"), |_, _, cx| cx.emit(GridEvent::Keys(KeyAction::Rename))))
                        .item(item(tr!("Duplicate Key…"), |_, _, cx| cx.emit(GridEvent::Keys(KeyAction::Duplicate))))
                })
                .separator()
                .item(item(tr!("Change Expiry…"), |_, _, cx| cx.emit(GridEvent::Keys(KeyAction::ChangeExpiry))))
                .item(item(tr!("Delete Keys…"), |_, _, cx| cx.emit(GridEvent::Keys(KeyAction::Delete))))
        };
        let stops = self.model.stops();
        let stop = |menu: PopupMenu, stop: &Stop| match stop {
            Stop::Query => menu.item(item(tr!("Stop Query…"), |_, _, cx| cx.emit(GridEvent::Stop(Stop::Query)))),
            Stop::Session => menu.item(item(tr!("Disconnect…"), |_, _, cx| cx.emit(GridEvent::Stop(Stop::Session)))),
        };
        menu.map(filter_by)
            .when(self.model.has_editable_rows(), edit)
            .when(self.model.has_keys(), keys)
            .when(!stops.is_empty(), |menu| stops.iter().fold(menu.separator(), stop))
            // Dozens of tables can refer to a central one.
            .scrollable(links.len() > MAX_LINKS)
            .when(!links.is_empty(), |menu| links.into_iter().enumerate().fold(menu.separator(), follow))
    }
}

/// Fits into a menu, whatever the key looks like.
fn short(name: &str) -> String {
    const MAX: usize = 60;
    if name.chars().count() <= MAX { name.to_owned() } else { name.chars().take(MAX).chain(['…']).collect() }
}
