// Without this, Windows opens a console window next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{process::ExitCode, sync::Arc};

use gpui_kit::assets::AllAssets;
use ripgrip_db::{KeychainSecrets, Store};

fn main() -> ExitCode {
    if let Some(done) = ripgrip_db::answer_ssh() {
        return done;
    }
    let store = Store::default_location().expect("this system has no settings directory");
    ripgrip_app::start_log(&store);
    gpui_kit::application().with_assets(AllAssets).run(move |cx| {
        // Windows shows notifications only for an app that it can name.
        cx.set_app_identity("io.github.chojs23.ripgrip", "ripgrip");
        ripgrip_app::init(cx);
        let window = ripgrip_app::open_window(store, Arc::new(KeychainSecrets), cx).expect("threads can be started");
        cx.spawn(async move |_| window.await.expect("a window can be opened")).detach();
        cx.activate(true);
    });
    ExitCode::SUCCESS
}
