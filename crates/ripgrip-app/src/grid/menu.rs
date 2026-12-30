//! The menus of a cell and of a column.

use gpui_kit::{
    Action, Context, Focusable as _, Window,
    assets::IconName,
    component::{
        Icon,
        input::{Copy, Paste},
        menu::{PopupMenu, PopupMenuItem},
        table::TableState,
    },
    prelude::{FluentBuilder as _, Styled as _},
};
use ripgrip_db::{ColumnLayout, SourceColor, condition, export::Format, status::Stop};

use super::{
    ChooseValue, CloneRow, CompareCells, DeleteRows, Edit, EditSql, FollowLink, GenerateUuid, Grid, GridEvent,
    GridModel, KeyAction, LoadFile, ManageColumns, PeekLink, SaveFile, SetDefault, SetNull, cells::Cells,
};
use crate::{
    clips,
    language::tr,
    settings::settings,
    source_dialog::color_name,
    theme::{dp, source_color},
};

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
        let sorted = self.model.sorted();
        let can_add = !sorted.is_empty() && sorted.iter().all(|(sorted, _)| *sorted != column);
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
                .when(can_add, |menu| menu.item(emit(tr!("Add to Sort"), GridEvent::Sort { column, adds: true })))
                .item(emit(tr!("Column Summary…"), GridEvent::Summarize { column }))
                .separator()
                .item(copy)
                .item(select)
                .separator()
                .item(item(if pinned { tr!("Unpin Column") } else { tr!("Pin Column") }, Self::toggle_pin))
                .item(item(tr!("Hide Column"), Self::hide).disabled(!can_hide))
                .item(item(tr!("Hide Other Columns"), Self::hide_others).disabled(!can_hide))
                .when(has_hidden, |menu| menu.item(item(tr!("Show All Columns"), |cells, _| cells.show_all())))
                .item(
                    emit(tr!("Manage Columns…"), GridEvent::ManageColumns(Some(column)))
                        .action(Box::new(ManageColumns)),
                )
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
        type Run<M> = fn(&mut Grid<M>, &mut Window, &mut Context<Grid<M>>);
        let item = |label: &'static str, run: Run<M>| {
            let grid = self.grid.clone();
            PopupMenuItem::new(label).on_click(move |_, window, cx| {
                let _ = grid.update(cx, |grid, cx| run(grid, window, cx));
            })
        };
        let with_key = |label, key: &dyn Action, run| item(label, run).action(key.boxed_clone());
        // The keys in the menu are those of the grid, and not of the table that it is made of.
        let menu = match self.grid.upgrade() {
            Some(grid) => menu.action_context(grid.focus_handle(cx)),
            None => menu,
        };
        let is_range = self.selection.is_some_and(|(first, last)| first != last);
        let table = self.model.table_columns(&self.shown);
        let (grid, formats) = (self.grid.clone(), Format::all_for(self.engine, &settings(cx).csv_styles, &table));
        // The table lends its own context, which the submenu of a menu does not take.
        let formats = PopupMenu::build(window, cx, move |menu, _, _| {
            formats.iter().fold(menu, |menu, format| {
                let (grid, format) = (grid.clone(), format.clone());
                menu.item(PopupMenuItem::new(format.label().to_owned()).on_click(move |_, _, cx| {
                    let _ = grid.update(cx, |_, cx| cx.emit(GridEvent::CopyRows(format.clone())));
                }))
            })
        });
        let has_list = self.selected_columns().is_some_and(|all| condition::has_list(self.engine, all.count()));
        let menu = menu
            .item(with_key(tr!("Copy"), &Copy, |grid, _, cx| grid.copy(cx)))
            .when(self.model.has_editable_rows(), |menu| {
                menu.item(with_key(tr!("Paste"), &Paste, |grid, _, cx| grid.paste(cx)))
            })
            .when(has_list, |menu| menu.item(item(tr!("Copy for IN"), |_, _, cx| cx.emit(GridEvent::CopyList))))
            .item(PopupMenuItem::submenu(tr!("Copy Rows As"), formats));
        let menu = menu.map(|menu| match is_range {
            true => menu.item(with_key(tr!("Compare Cells"), &CompareCells, |_, _, cx| cx.emit(GridEvent::Compare))),
            false => menu.item(with_key(tr!("Save to File…"), &SaveFile, |_, _, cx| cx.emit(GridEvent::SaveFile))),
        });
        let Some((row, column)) = self.selection.map(|(_, (row, column))| (row, self.shown[column])) else {
            return menu;
        };
        let edit = |menu: PopupMenu| {
            let cell = self.model.can_edit(row, column);
            menu.when(cell, |menu| {
                menu.item(with_key(tr!("Edit"), &Edit, |grid, window, cx| grid.edit(true, window, cx)))
            })
            .when(cell && self.model.takes_sql(), |menu| {
                menu.item(with_key(tr!("Edit as SQL"), &EditSql, |grid, window, cx| grid.edit_sql(window, cx)))
            })
            .when(self.model.has_choices(row, column), |menu| {
                menu.item(with_key(tr!("Choose Value"), &ChooseValue, |grid, window, cx| grid.choose(window, cx)))
            })
            .when(cell && self.model.takes_null(), |menu| {
                menu.item(with_key(tr!("Set NULL"), &SetNull, |_, _, cx| cx.emit(GridEvent::SetNull)))
            })
            .map(|menu| {
                let label = match (self.model.has_defaults(), self.model.is_field(column)) {
                    (true, _) => tr!("Set DEFAULT"),
                    (_, true) => tr!("Remove Field"),
                    _ => return menu,
                };
                menu.when(cell, |menu| {
                    menu.item(with_key(label, &SetDefault, |_, _, cx| cx.emit(GridEvent::SetDefault)))
                })
            })
            .when(cell, |menu| {
                menu.item(with_key(tr!("Generate UUID"), &GenerateUuid, |_, _, cx| cx.emit(GridEvent::SetUuid)))
                    .item(with_key(tr!("Load from File…"), &LoadFile, |_, _, cx| cx.emit(GridEvent::LoadFile)))
            })
            .separator()
            .item(with_key(tr!("Clone Row"), &CloneRow, |_, _, cx| cx.emit(GridEvent::CloneRow)))
            .item(with_key(tr!("Delete Rows"), &DeleteRows, |_, _, cx| cx.emit(GridEvent::DeleteRows)))
            .item(item(tr!("Revert Rows"), |_, _, cx| cx.emit(GridEvent::RevertRows)))
        };
        let row_color = self.model.color_by(row, column).map(|now| self.color_menu(now, window, cx));
        let (grid, conditions) = (self.grid.clone(), self.model.conditions(row, column));
        let filter_by = |menu: PopupMenu| {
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
        let peek = with_key(tr!("Preview Referenced Rows"), &PeekLink, |grid, _, cx| grid.peek(cx));
        let follow = |menu: PopupMenu, (index, name): (usize, String)| {
            let grid = self.grid.clone();
            let go = PopupMenuItem::new(tr!("Go to {name}", name = short(&name))).on_click(move |_, _, cx| {
                let _ = grid.update(cx, |_, cx| cx.emit(GridEvent::Follow(index)));
            });
            // The key only goes to the first one.
            menu.item(go.when(index == 0, |go| go.action(Box::new(FollowLink))))
        };
        let is_one = self.selected_rows().is_some_and(|rows| rows.start() == rows.end());
        let keys = |menu: PopupMenu| {
            menu.separator()
                .item(item(tr!("New Key…"), |_, _, cx| cx.emit(GridEvent::Keys(KeyAction::New))))
                .when(is_one, |menu| {
                    menu.item(item(tr!("Rename Key…"), |_, _, cx| cx.emit(GridEvent::Keys(KeyAction::Rename)))).item(
                        with_key(tr!("Duplicate Key…"), &CloneRow, |_, _, cx| {
                            cx.emit(GridEvent::Keys(KeyAction::Duplicate))
                        }),
                    )
                })
                .separator()
                .item(item(tr!("Change Expiry…"), |_, _, cx| cx.emit(GridEvent::Keys(KeyAction::ChangeExpiry))))
                .item(with_key(tr!("Delete Keys…"), &DeleteRows, |_, _, cx| {
                    cx.emit(GridEvent::Keys(KeyAction::Delete))
                }))
        };
        let stops = self.model.stops();
        let stop = |menu: PopupMenu, stop: &Stop| match stop {
            Stop::Query => menu.item(item(tr!("Stop Query…"), |_, _, cx| cx.emit(GridEvent::Stop(Stop::Query)))),
            Stop::Session => menu.item(item(tr!("Disconnect…"), |_, _, cx| cx.emit(GridEvent::Stop(Stop::Session)))),
        };
        menu.map(filter_by)
            .when_some(row_color, PopupMenu::item)
            .when(self.model.has_editable_rows(), edit)
            .when(self.model.has_keys(), keys)
            .when(!stops.is_empty(), |menu| stops.iter().fold(menu.separator(), stop))
            // Dozens of tables can refer to a central one.
            .scrollable(links.len() > MAX_LINKS)
            .when(!links.is_empty(), |menu| links.into_iter().enumerate().fold(menu.separator().item(peek), follow))
            .when(self.model.has_related(), |menu| {
                menu.separator()
                    .item(item(tr!("Export with Related Rows…"), |_, _, cx| cx.emit(GridEvent::ExportRelated)))
            })
    }

    /// The colors for all rows with the value of the current cell. They have this one now.
    fn color_menu(
        &self,
        now: Option<SourceColor>,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenuItem {
        let grid = self.grid.clone();
        let colors = PopupMenu::build(window, cx, move |menu, _, _| {
            let none = now.map(|_| None);
            SourceColor::ALL.map(Some).into_iter().chain(none).fold(menu, |menu, color| {
                let (grid, is_on) = (grid.clone(), color.is_some() && color == now);
                let item = PopupMenuItem::new(color_name(color)).checked(is_on).on_click(move |_, _, cx| {
                    let _ = grid.update(cx, |_, cx| cx.emit(GridEvent::ColorRows(color)));
                });
                // An icon takes the place of the check mark.
                let icon = if is_on { IconName::SquareCheck } else { IconName::Square };
                menu.item(match color {
                    Some(color) => item.icon(Icon::new(icon).size(dp(14.)).text_color(source_color(color))),
                    None => item,
                })
            })
        });
        PopupMenuItem::submenu(tr!("Row Color"), colors)
    }
}

/// Fits into a menu, whatever the key looks like.
fn short(name: &str) -> String {
    const MAX: usize = 60;
    if name.chars().count() <= MAX { name.to_owned() } else { name.chars().take(MAX).chain(['…']).collect() }
}
