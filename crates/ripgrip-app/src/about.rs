//! What this app is, and what it runs on.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::{
    App, FontWeight, Image, ImageFormat, SharedString, Window,
    component::{
        WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    div, img,
    prelude::*,
};

use crate::{
    app::NAME,
    clips,
    language::{self, tr},
    theme::{SMALL_TEXT, dp, palette},
    widgets::{dialog_button, plain, small_text, spoken},
};

const ICON: &[u8] = include_bytes!("../../../packaging/icon.svg");

/// Only the packages know the commit they are made of.
const COMMIT: Option<&str> = match option_env!("RIPGRIP_BUILD") {
    None => option_env!("GITHUB_SHA"),
    commit => commit,
};

pub fn is_package() -> bool {
    COMMIT.is_some()
}

/// Such as `0.1.0 (a3202c2f10)`.
pub fn version() -> String {
    let version = env!("CARGO_PKG_VERSION");
    match COMMIT {
        Some(commit) => format!("{version} ({})", commit.get(..10).unwrap_or(commit)),
        None => version.to_owned(),
    }
}

/// Where the manual is in the language of the app. The English one is at the top.
pub fn manual() -> String {
    let folder = language::code(language::current()).map(|code| format!("{code}/")).unwrap_or_default();
    format!("https://ripgrip.dev/manual/{folder}")
}

/// Such as `macOS 26.1, aarch64`.
pub fn system() -> String {
    let name = system_name().unwrap_or_else(|| std::env::consts::OS.to_owned());
    format!("{name}, {}", std::env::consts::ARCH)
}

#[cfg(target_os = "macos")]
fn system_name() -> Option<String> {
    let facts = std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist").ok()?;
    let (_, rest) = facts.split_once("<key>ProductVersion</key>")?;
    let (_, rest) = rest.split_once("<string>")?;
    Some(format!("macOS {}", rest.split_once("</string>")?.0))
}

#[cfg(windows)]
fn system_name() -> Option<String> {
    use std::os::windows::process::CommandExt as _;
    // `CREATE_NO_WINDOW`: a console would show up for a moment otherwise.
    let ver = std::process::Command::new("cmd").args(["/C", "ver"]).creation_flags(0x0800_0000).output().ok()?;
    // Such as `Microsoft Windows [Version 10.0.26100.1742]`, in the language of the system.
    let text = String::from_utf8_lossy(&ver.stdout).into_owned();
    let version: String = text.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| *c != ']').collect();
    Some(format!("Windows {version}"))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system_name() -> Option<String> {
    let facts = std::fs::read_to_string("/etc/os-release").ok()?;
    let name = facts.lines().find_map(|line| line.strip_prefix("PRETTY_NAME="))?;
    Some(name.trim_matches('"').to_owned())
}

/// What somebody who looks for the cause of a problem has to know. The names stay in English, as
/// that may be another person.
pub fn facts(window: &Window) -> Vec<(&'static str, String)> {
    let mut facts = vec![("Version", version()), ("System", system())];
    if let Some(gpu) = window.gpu_specs() {
        facts.push(("Graphics", format!("{} ({} {})", gpu.device_name, gpu.driver_name, gpu.driver_info)));
    }
    facts
}

/// The licences of all libraries, which every package has in a place of its own.
fn licenses() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let folders = [
        "../Resources/licenses",
        "../share/doc/ripgrip",
        "licenses",
        // For those who work on the app. In a package, this would give away where it was made.
        #[cfg(debug_assertions)]
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging"),
    ];
    let files = folders.map(|folder| program.parent().unwrap_or(Path::new("")).join(folder).join("licenses.html"));
    files.into_iter().find(|file| file.is_file())
}

pub fn open(settings: &Path, window: &mut Window, cx: &mut App) {
    let icon = Arc::new(Image::from_bytes(ImageFormat::Svg, ICON.to_vec()));
    let (facts, licenses, settings) = (facts(window), licenses(), settings.to_owned());
    window.open_dialog(cx, move |dialog, _, cx| {
        let colors = palette(cx);
        let lines = facts.iter().map(|(name, value)| {
            let name = match *name {
                "Version" => tr!("Version"),
                "System" => tr!("System"),
                _ => tr!("Graphics"),
            };
            small_text(format!("{name}: {value}"), colors.text)
        });
        let title = div().text_size(dp(22.)).font_weight(FontWeight::SEMIBOLD).child(NAME);
        let about =
            v_flex().min_w_0().gap(dp(6.)).child(title).child(v_flex().py(dp(6.)).gap(dp(4.)).children(lines)).child(
                spoken(tr!("Open source, Apache License 2.0")).text_size(SMALL_TEXT).text_color(colors.text_muted),
            );
        let folder = settings.clone();
        let folder = dialog_button(Button::new("folder").label(tr!("Settings Folder")), move |_, cx| {
            cx.reveal_path(&folder);
        });
        let licenses = licenses.clone().map(|file| {
            let button = Button::new("licenses").label(tr!("Open-Source Licenses"));
            dialog_button(button, move |_, cx| cx.open_with_system(&file))
        });
        let copied = facts.iter().map(|(name, value)| format!("{name}: {value}")).collect::<Vec<_>>().join("\n");
        let copied = SharedString::from(format!("{NAME}\n{copied}"));
        let copy = dialog_button(Button::new("copy").label(tr!("Copy and Close")), move |window, cx| {
            clips::copy(copied.to_string(), cx);
            window.close_dialog(cx);
        });
        let close =
            dialog_button(Button::new("close").label(tr!("Close")).primary(), |window, cx| window.close_dialog(cx));
        plain(dialog, dp(560.), cx)
            .title(tr!("About ripgrip"))
            .child(h_flex().items_start().gap(dp(20.)).child(img(icon.clone()).size(dp(88.)).flex_none()).child(about))
            .footer(
                h_flex().gap(dp(8.)).child(folder).children(licenses).child(div().flex_1()).child(copy).child(close),
            )
    });
}
