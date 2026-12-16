//! The ripdatagrip user interface.
//!
//! [`App`] draws the window and owns all state. Database work runs in
//! `backend`, and answers are picked up once per frame.

mod action;
mod app;
mod backend;
mod console;
mod editor;
mod explorer;
mod grid;
mod icons;
mod results;
mod source_dialog;
mod table_tab;
mod theme;
mod widgets;

pub use app::App;
