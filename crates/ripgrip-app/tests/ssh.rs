//! Needs the real app, because `ssh` starts it to ask for the password.

use ripgrip_db::{Credentials, DataSource, Engine, Session, Ssh, Tunnels};

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn logs_in_to_an_ssh_server_with_a_password() {
    let directory = tempfile::tempdir().unwrap();
    let (config, known_hosts) = (directory.path().join("config"), directory.path().join("known_hosts"));
    let keys = std::process::Command::new("ssh-keyscan").args(["-p", "52222", "127.0.0.1"]).output().unwrap();
    std::fs::write(&known_hosts, keys.stdout).unwrap();
    let text = format!("Host bastion\n HostName 127.0.0.1\n UserKnownHostsFile \"{}\"\n", known_hosts.display());
    std::fs::write(&config, text).unwrap();

    let tunnels = Tunnels::with_config(config).with_askpass(env!("CARGO_BIN_EXE_ripgrip").into());
    let ssh = Some(Ssh { server: "visitor@bastion:52222".into(), ..Ssh::default() });
    let source =
        DataSource { host: "postgres".into(), user: "postgres".into(), ssh, ..DataSource::new(Engine::Postgres) };
    let credentials = Credentials { password: Some("ripgrip".into()), ssh: Some("ripgrip-ssh".into()) };
    Session::connect(&source, &credentials, &tunnels).await.unwrap();
}
