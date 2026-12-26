//! The ripgrip user interface.
//!
//! [`MainWindow`] holds the tabs and handles what the panels ask for. Every panel is
//! an entity with its own state. Database work runs in `backend`, and its answers
//! arrive as events on the UI thread.

mod about;
mod action;
mod app;
mod attribute_dialog;
mod backend;
mod change_dialog;
mod channels_tab;
mod chart;
mod clips;
mod cloud_dialog;
mod compare_rows_tab;
mod compare_tab;
mod console;
mod console_session;
mod copy_dialog;
mod csv_styles_dialog;
mod data_search_tab;
mod data_view;
mod ddl_tab;
mod debug_tab;
mod diagnostics;
mod diagram_tab;
mod diff_dialog;
mod diff_view;
mod dump_dialog;
mod editor;
mod explorer;
mod files;
mod files_panel;
mod filter_dialog;
mod go_to;
mod grants_dialog;
mod grid;
mod groups_view;
mod import_dialog;
mod import_new_dialog;
mod key_dialogs;
mod key_folders;
mod keys;
mod language;
mod line_dialog;
mod map;
mod notifications;
mod object_dialogs;
mod output;
mod panel;
mod parameters;
mod pick_dialog;
mod place;
mod plan_view;
mod portable_dialog;
mod record_panel;
mod redis_tab;
mod results;
mod roles_dialog;
mod schema_dialog;
mod search_list;
mod settings;
mod settings_dialog;
mod shortcuts_dialog;
mod source_dialog;
mod statement_list;
mod statement_output;
mod status_tab;
mod stop_dialog;
mod table_data;
mod table_dialog;
mod table_tab;
mod tasks;
mod templates_dialog;
#[cfg(test)]
mod tests;
mod theme;
mod tool_dialog;
mod widgets;
mod work_dialog;
mod workspace;

pub use app::{MainWindow, init, open_window};
pub use backend::Backend;
pub use diagnostics::start_log;
