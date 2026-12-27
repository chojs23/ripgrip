// Without this, Windows opens a console window next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{process::ExitCode, sync::Arc};

use gpui_kit::assets::AllAssets;
use ripgrip_db::{KeychainSecrets, Store};
use tokio::sync::mpsc;

fn main() -> ExitCode {
    if let Some(done) = ripgrip_db::answer_ssh() {
        return done;
    }
    let store = Store::default_location().expect("this system has no settings directory");
    let (files, inbox) = mpsc::unbounded_channel();
    if !ripgrip_db::takes_files(&store, ripgrip_app::files_in_arguments(), files.clone()) {
        return ExitCode::SUCCESS;
    }
    ripgrip_app::start_log(&store);
    let app = gpui_kit::application().with_assets(AllAssets);
    app.on_open_urls(move |urls| drop(files.send(ripgrip_app::files_in_urls(&urls))));
    app.run(move |cx| {
        // Windows shows notifications only for an app that it can name.
        cx.set_app_identity("io.github.chojs23.ripgrip", "ripgrip");
        ripgrip_app::init(cx);
        let window = ripgrip_app::open_window(store, Arc::new(KeychainSecrets), cx).expect("threads can be started");
        ripgrip_app::open_files(window, inbox, cx);
        cx.activate(true);
    });
    ExitCode::SUCCESS
}
