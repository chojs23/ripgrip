use std::fs;

use ripgrip_db::update::Channel;

use super::*;
use crate::{about, updates::Updates};

#[path = "../../../ripgrip-db/tests/all/release/mod.rs"]
mod release;

#[test]
fn a_newer_version_is_downloaded_and_installed_from_the_settings() {
    let folder = tempfile::tempdir().unwrap();
    let [files, installed] = ["release", "installed"].map(|name| folder.path().join(name));
    fs::create_dir(&files).unwrap();
    let (program, place) = release::package("9.8.7", &files, &installed);
    let (address, key) = release::publish("9.8.7", &files);

    let mut app = Driver::open();
    app.act(|_, cx| Updates::use_releases(Channel::new(address, &key), place, cx));
    app.click("Help");
    app.click_role(Role::MenuItem, "Check for Updates…");
    app.until_label("Version 9.8.7 is available");
    app.until_label(&about::version());
    app.screenshot("update-found");
    app.click("Update");
    app.until_label("Restart to Update");
    app.screenshot("update-ready");
    assert_eq!(fs::read_to_string(&program).unwrap(), "0.1.0");
    app.act(|_, cx| Updates::restart(cx));
    assert_eq!(fs::read_to_string(&program).unwrap(), "9.8.7");
}
