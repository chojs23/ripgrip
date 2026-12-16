// Without this, Windows opens a console window next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;

use rdg_app::App;
use rdg_db::{KeychainSecrets, Store};

fn main() -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("ripdatagrip")
        .with_app_id("ripdatagrip")
        .with_inner_size([1280.0, 820.0])
        .with_min_inner_size([800.0, 500.0]);
    if cfg!(target_os = "macos") {
        // The app draws its own title bar around the native window buttons.
        viewport = viewport.with_fullsize_content_view(true).with_title_shown(false).with_titlebar_shown(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        #[cfg(target_os = "macos")]
        event_loop_builder: Some(Box::new(|builder| {
            // The default menu quits the process at once on Cmd+Q. The app handles
            // that key itself, so that it can ask about changes that are not saved.
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_default_menu(false);
        })),
        ..Default::default()
    };
    eframe::run_native(
        "ripdatagrip",
        options,
        Box::new(|cc| {
            let store = Store::default_location().ok_or("this system has no settings directory")?;
            Ok(Box::new(App::new(cc, store, Arc::new(KeychainSecrets))?))
        }),
    )
}
