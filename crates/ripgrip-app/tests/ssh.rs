//! Needs the real app, because `ssh` starts it to ask for the password.

use ripgrip_db::{Credentials, DataSource, Engine, ErrorKind, Session, Ssh, Tunnels};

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

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs docker compose up"]
async fn goes_to_a_new_ssh_server_after_the_user_has_accepted_its_key() {
    let directory = tempfile::tempdir().unwrap();
    let (config, known_hosts) = (directory.path().join("config"), directory.path().join("known_hosts"));
    let text = format!(
        "Host bastion\n HostName 127.0.0.1\n UserKnownHostsFile \"{}\"\n GlobalKnownHostsFile none\n",
        known_hosts.display()
    );
    std::fs::write(&config, text).unwrap();

    let tunnels = Tunnels::with_config(config).with_askpass(env!("CARGO_BIN_EXE_ripgrip").into());
    let ssh = Some(Ssh { server: "tunnel@bastion:52222".into(), ..Ssh::default() });
    let source =
        DataSource { host: "postgres".into(), user: "postgres".into(), ssh, ..DataSource::new(Engine::Postgres) };
    let credentials = Credentials { password: Some("ripgrip".into()), ssh: None };
    let error = Session::connect(&source, &credentials, &tunnels).await.err().unwrap();
    assert_eq!(error.kind, ErrorKind::SshHost, "{error}");
    let fingerprint = error.unknown_key().unwrap();

    let list = std::process::Command::new("ssh-keyscan").args(["-p", "52222", "127.0.0.1"]).output().unwrap();
    let keys = directory.path().join("keys");
    std::fs::write(&keys, list.stdout).unwrap();
    let real = std::process::Command::new("ssh-keygen").arg("-lf").arg(&keys).output().unwrap();
    let real = String::from_utf8(real.stdout).unwrap();
    assert!(real.contains(fingerprint), "{fingerprint} is not in {real}");

    tunnels.accept(fingerprint);
    Session::connect(&source, &credentials, &tunnels).await.unwrap();
    assert!(!std::fs::read_to_string(&known_hosts).unwrap().is_empty());
}
