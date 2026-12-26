use super::*;
use crate::settings::settings;

/// The proxy of `compose.yaml` knows the server as `redis`, which means nothing to this computer.
#[test]
#[ignore = "needs the servers of compose.yaml"]
fn a_server_is_reached_through_the_proxy_of_the_settings() {
    let folder = tempfile::tempdir().unwrap();
    let source = DataSource { name: "far away".into(), host: "redis".into(), ..DataSource::new(Engine::Redis) };
    Store::new(folder.path()).save_sources(&[source]).unwrap();
    let mut app = Driver::start(folder);
    app.click("Settings");
    app.click_role(Role::ListItem, "Network");
    app.click("Proxy");
    app.click_field("Host");
    app.type_text("localhost");
    app.click_field("Port");
    app.type_text("51080");
    app.click_field("User");
    app.type_text("ada");
    app.click_role(Role::PasswordInput, "Password");
    app.type_text("ripgrip-proxy");
    app.screenshot("proxy");
    app.click("OK");
    app.until_label("Proxy");
    app.screenshot("proxy set");
    assert!(!app.act(|_, cx| serde_json::to_string(settings(cx)).unwrap()).contains("ripgrip-proxy"));
    app.key("escape");

    app.open_tree_item("far away");
    app.enter_password();
    app.until_role(Role::TreeItem, "db0");
}
