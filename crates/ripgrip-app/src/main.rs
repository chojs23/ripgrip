// Without this, Windows opens a console window next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{ops::ControlFlow, process::ExitCode};

use gpui_kit::assets::AllAssets;
use ripgrip_db::{Asked, Store, Wish, keychain};
use tokio::sync::mpsc;

fn main() -> ExitCode {
    if let Some(done) = ripgrip_db::answer_ssh() {
        return done;
    }
    let store = Store::default_location().expect("this system has no settings directory");
    let wish = match ripgrip_app::command(&store) {
        ControlFlow::Continue(wish) => wish,
        ControlFlow::Break(done) => return done,
    };
    let (wishes, inbox) = mpsc::unbounded_channel();
    if !ripgrip_db::has_to_start(&store, wish, wishes.clone()) {
        return ExitCode::SUCCESS;
    }
    ripgrip_app::start_log(&store);
    let app = gpui_kit::application().with_assets(AllAssets);
    app.on_open_urls(move |urls| {
        let _ = wishes.send(Asked::new(Wish::open(ripgrip_app::files_in_urls(&urls))));
    });
    app.run(move |cx| {
        // Windows shows notifications only for an app that it can name.
        cx.set_app_identity("io.github.chojs23.ripgrip", "ripgrip");
        ripgrip_app::init(cx);
        let window = ripgrip_app::open_window(store, keychain(), cx).expect("threads can be started");
        ripgrip_app::grant_wishes(window, inbox, cx);
        cx.activate(true);
    });
    ExitCode::SUCCESS
}
