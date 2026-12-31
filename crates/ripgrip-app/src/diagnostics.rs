//! Helps to find the cause of a problem afterwards.

use std::{backtrace::Backtrace, fmt::Write as _, panic};

use gpui_kit::Window;
use ripgrip_db::{DataSource, Engine, LogFile, Proxy, Settings, Store};

use crate::{about, app::NAME};

/// Writes to the log from now on, also about a crash.
pub fn start_log(store: &Store) {
    LogFile::new(store).install();
    log::info!("{NAME} {} on {}", about::version(), about::system());
    let usual = panic::take_hook();
    panic::set_hook(Box::new(move |panic| {
        log::error!("{panic}\n{}", Backtrace::force_capture());
        usual(panic);
    }));
}

/// All that somebody may ask for who looks into a problem, for the user to read and to send. It has
/// no passwords, SQL or data, but the log names data sources and servers.
pub fn report(sources: &[DataSource], settings: &Settings, log: &str, window: &Window) -> String {
    let mut report = String::new();
    let mut line = |text: &str| report.extend([text, "\n"]);
    for (name, value) in about::facts(window) {
        line(&format!("{name}: {value}"));
    }
    line("\nData sources");
    for engine in Engine::ALL {
        let sources: Vec<_> = sources.iter().filter(|source| source.engine == engine).collect();
        if !sources.is_empty() {
            let count = |what: fn(&DataSource) -> bool| sources.iter().filter(|source| what(source)).count();
            let (tunnels, read_only) = (count(|source| source.ssh.is_some()), count(|source| source.read_only));
            line(&format!("{}: {} ({tunnels} with SSH, {read_only} read-only)", engine.label(), sources.len()));
        }
    }
    line("\nSettings");
    // Templates and macros are texts of the user, and the proxy has a user name.
    let proxy = settings.proxy.as_ref().map(|proxy| Proxy { kind: proxy.kind, ..Proxy::default() });
    let settings = Settings { templates: Vec::new(), macros: Vec::new(), proxy, ..settings.clone() };
    line(&serde_json::to_string_pretty(&settings).unwrap_or_default());
    line("\nLog");
    let _ = report.write_str(log);
    report
}
