//! Lends data sources to an AI tool. The test takes the part of the tool.

use std::net::TcpStream;

use super::*;

/// What the settings of a client say about the way in.
#[derive(Clone)]
struct Tool {
    address: String,
    key: String,
}

impl Tool {
    fn new(settings: &str) -> Self {
        let settings: serde_json::Value = serde_json::from_str(settings).unwrap();
        let server = &settings["mcpServers"]["ripgrip"];
        let address = server["url"].as_str().unwrap().trim_start_matches("http://").trim_end_matches("/mcp");
        Self { address: address.into(), key: server["headers"]["Authorization"].as_str().unwrap().into() }
    }

    fn query(&self, sql: &str) -> Option<String> {
        self.call("run_query", sql)
    }

    /// The answer of the app. `None` if nobody is there, or not any more.
    fn call(&self, tool: &str, sql: &str) -> Option<String> {
        let body = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{tool}","arguments":{{"data_source":"shop","statement":"{sql}"}}}}}}"#
        );
        let mut stream = TcpStream::connect(&self.address).ok()?;
        let head = format!(
            "POST /mcp HTTP/1.1\r\nHost: {}\r\nAuthorization: {}\r\nUser-Agent: robot/1.0\r\n\
             Content-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
            self.address,
            self.key,
            body.len()
        );
        stream.write_all((head + &body).as_bytes()).ok()?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer).ok()?;
        Some(answer)
    }
}

#[test]
fn an_ai_tool_reads_what_the_user_lends_it() {
    let mut app = Driver::open();
    app.run_command("MCP Server");
    app.click("Enable MCP server");
    app.until_label("MCP Server On");
    app.click("shop");
    app.click("Copy Config");
    app.until_label("Copied");
    let tool = Tool::new(&app.clipboard());
    let answer = tool.query("SELECT name FROM customers ORDER BY id LIMIT 1").unwrap();
    assert!(answer.contains("Ada Park"), "{answer}");
    assert!(tool.query("DELETE FROM customers").unwrap().contains("Only statements that read run here"));

    app.click("shop");
    // The server starts again for this, and nobody answers in between.
    app.until("the tool to lose the data source", |_| {
        tool.query("SELECT 1")?.contains("has not chosen any data source").then_some(())
    });
    app.click("Enable MCP server");
    app.until("the end of the server", |_| tool.query("SELECT 1").is_none().then_some(()));
    app.click("Close");

    app.run_command("SQL Log");
    app.until_label("SQL Log");
    app.type_text("robot delete");
    app.screenshot("mcp server log");
    app.key("enter");
    assert_eq!(app.clipboard(), "DELETE FROM customers");
}

#[test]
fn an_ai_tool_changes_what_the_user_allows() {
    let folder = Driver::folder_with(&[("shop", SHOP)]);
    // This user has Claude Code, with settings of its own.
    let settings = folder.path().join("home/.claude.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, r#"{"theme":"dark"}"#).unwrap();
    let mut app = Driver::start(folder);
    app.run_command("MCP Server");
    app.click("Enable MCP server");
    app.until_label("MCP Server On");
    app.click("shop");
    app.click("Access to shop");
    app.click_role(Role::MenuItem, "Read and write");
    app.click("Auto-Configure Claude Code");
    app.until_label("Restart it to connect");
    app.screenshot("mcp server");
    let settings = std::fs::read_to_string(settings).unwrap();
    assert!(settings.contains(r#""theme": "dark""#), "{settings}");
    let tool = Tool::new(&settings);
    app.click("Close");
    // The server starts again after each change of the access.
    app.until("the server", |_| tool.query("SELECT 1").map(drop));

    let execute = |sql: &'static str| {
        let tool = tool.clone();
        std::thread::spawn(move || tool.call("execute_statement", sql).unwrap())
    };
    let name = "SELECT name FROM customers WHERE id = 1";
    let before = app.scalar(name);
    let refused = execute("UPDATE customers SET name = 'Nobody' WHERE id = 1");
    app.until_label("Allow robot to run this?");
    app.screenshot("mcp server question");
    app.key("enter");
    assert!(refused.join().unwrap().contains("The user has refused this statement"));
    assert_eq!(app.scalar(name), before);

    let allowed = execute("UPDATE customers SET name = 'Ada Lovelace' WHERE id = 1");
    app.until_label("Allow robot to run this?");
    // The button waits until the user can have read the statement.
    app.cx.advance_clock(Duration::from_secs(1));
    app.click("Run");
    assert!(allowed.join().unwrap().contains(r#"{\"changed_rows\":1}"#));
    assert_eq!(app.scalar(name), "Ada Lovelace");

    let refused = execute("DROP TABLE customers");
    app.until_label("Drops customers with all its rows.");
    app.screenshot("mcp server warning");
    app.key("enter");
    assert!(refused.join().unwrap().contains("The user has refused this statement"));

    app.choose_in_menu(Role::TreeItem, "shop", "Undo Executed Changes…");
    app.until_label("Undo Executed Changes of shop");
    app.key("enter");
    app.until_label("1 changed");
    app.click("Submit");
    app.until_scalar(name, &before);
}

#[test]
fn each_client_has_a_menu_of_its_own() {
    let folder = Driver::folder_with(&[("shop", SHOP)]);
    for client in [".claude", ".codex", ".copilot"] {
        std::fs::create_dir_all(folder.path().join("home").join(client)).unwrap();
    }
    let mut app = Driver::start(folder);
    app.run_command("MCP Server");
    app.click("Enable MCP server");
    app.until_label("MCP Server On");
    app.click("More for Codex");
    app.until_role(Role::MenuItem, "Copy Config");
    app.screenshot("mcp server menu");
    app.click_role(Role::MenuItem, "Copy Config");
    assert!(app.clipboard().contains("[mcp_servers.ripgrip]"), "{}", app.clipboard());
}
