//! Lends data sources to an AI tool. The test takes the part of the tool.

use std::net::TcpStream;

use super::*;

/// What the command for the terminal has to say about the way in.
struct Tool {
    address: String,
    key: String,
}

impl Tool {
    fn new(command: &str) -> Self {
        let address = command.split_once("http://").unwrap().1.split_once("/mcp").unwrap().0;
        let key = command.split_once("Authorization: ").unwrap().1.trim_end_matches('"');
        Self { address: address.into(), key: key.into() }
    }

    /// The answer of the app. `None` if nobody is there.
    fn query(&self, sql: &str) -> Option<String> {
        let body = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"run_query","arguments":{{"data_source":"shop","statement":"{sql}"}}}}}}"#
        );
        let mut stream = TcpStream::connect(&self.address).ok()?;
        let head = format!(
            "POST /mcp HTTP/1.1\r\nHost: {}\r\nAuthorization: {}\r\nUser-Agent: robot/1.0\r\n\
             Content-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
            self.address,
            self.key,
            body.len()
        );
        stream.write_all((head + &body).as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        Some(answer)
    }
}

#[test]
fn an_ai_tool_reads_what_the_user_lends_it() {
    let mut app = Driver::open();
    app.run_command("AI Tools");
    app.until_label("No AI tool can reach ripgrip");
    app.screenshot("ai tools off");
    app.click("Let AI tools read data sources");
    app.until_label("AI Tools On");
    app.click("shop");
    app.screenshot("ai tools on");
    app.click("Copy Command for Claude Code");
    app.until_label("Copied");
    let command = app.clipboard();
    assert!(command.starts_with("claude mcp add --transport http --scope user ripgrip http://127.0.0.1:"), "{command}");
    let tool = Tool::new(&command);
    let answer = tool.query("SELECT name FROM customers ORDER BY id LIMIT 1").unwrap();
    assert!(answer.contains("Ada Park"), "{answer}");
    assert!(tool.query("DELETE FROM customers").unwrap().contains("Only statements that read run here"));

    app.click("shop");
    app.until("the tool to lose the data source", |_| {
        tool.query("SELECT 1").filter(|answer| answer.contains("has not chosen any data source"))
    });
    app.click("Let AI tools read data sources");
    app.until("the end of the server", |_| tool.query("SELECT 1").is_none().then_some(()));
    app.click("Close");

    app.run_command("SQL Log");
    app.until_label("SQL Log");
    app.type_text("robot delete");
    app.screenshot("ai tools log");
    app.key("enter");
    assert_eq!(app.clipboard(), "DELETE FROM customers");
}
