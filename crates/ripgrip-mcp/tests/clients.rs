//! Writes into the settings of other programs, in a home folder of its own.

use std::fs;

use ripgrip_mcp::clients::{Client, Way};

#[test]
fn a_client_gets_the_way_and_keeps_its_own_settings() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let way = Way { address: "http://127.0.0.1:17433/mcp".into(), key: "a-key".into() };
    let newer = Way { key: "another".into(), ..way.clone() };
    // The numbers are such that a careless reader changes them.
    let own = r#"{
  "theme": "dark",
  "cost": 0.12345678901234568,
  "mcpServers": {
    "other": {
      "command": "x"
    }
  },
  "last": "한국어"
}
"#;
    let toml = "# mine\nmodel = \"x\" # the best\n\n[mcp_servers.other]\ncommand = \"x\"\n";
    for client in Client::ALL {
        assert!(!client.is_installed(home));
        let (file, before) = (client.file(home), if client == Client::Codex { toml } else { own });
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, before).unwrap();
        assert!(client.is_installed(home) && !client.is_configured(home, &way));

        client.configure(home, &way).unwrap();
        client.configure(home, &newer).unwrap();
        assert!(client.is_configured(home, &newer) && !client.is_configured(home, &way));
        let after = fs::read_to_string(&file).unwrap();
        for line in before.lines().filter(|line| !matches!(line.trim(), "}" | "}," | "{" | "")) {
            assert!(after.lines().any(|other| other.trim_end_matches(',') == line.trim_end_matches(',')), "{after}");
        }

        // A new file is what the user can also copy.
        fs::remove_file(&file).unwrap();
        client.configure(home, &way).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), client.config(&way));
    }
}
