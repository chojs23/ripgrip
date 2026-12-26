use super::*;

/// Asks the server that `compose.yaml` has in place of AWS.
fn rds(request: &str) -> String {
    let mut server = std::net::TcpStream::connect(("127.0.0.1", 55000)).unwrap();
    let key =
        "AWS4-HMAC-SHA256 Credential=test/20260101/ap-northeast-2/rds/aws4_request, SignedHeaders=host, Signature=0";
    let body = format!("Version=2014-10-31&Action={request}");
    let request = format!(
        "POST / HTTP/1.1\r\nHost: rds.ap-northeast-2.amazonaws.com\r\nConnection: close\r\nAuthorization: {key}\r\n\
         Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    server.write_all(request.as_bytes()).unwrap();
    let mut reply = String::new();
    server.read_to_string(&mut reply).unwrap();
    reply
}

#[test]
#[ignore = "needs docker compose up"]
fn databases_of_an_aws_account_become_data_sources() {
    let login = "MasterUsername=admin&MasterUserPassword=secret-1234";
    rds(&format!("CreateDBCluster&DBClusterIdentifier=shop&Engine=aurora-postgresql&{login}"));
    let size = "DBInstanceClass=db.t3.micro&AllocatedStorage=20";
    rds(&format!("CreateDBInstance&DBInstanceIdentifier=crm&Engine=mysql&{size}&{login}"));
    assert!(rds("DescribeDBInstances").contains("crm"));

    let folder = tempfile::tempdir().unwrap();
    let (name, host, database) = ("account".into(), "http://127.0.0.1:55000".into(), "ap-northeast-2".into());
    let source = DataSource { name, host, database, ..DataSource::new(Engine::DynamoDb) };
    Store::new(folder.path()).save_sources(&[source]).unwrap();
    let mut app = Driver::start(folder);
    app.choose_in_menu(Role::TreeItem, "account", "Find More in This Account…");
    app.screenshot("cloud empty");
    app.click("Find");
    app.until_role(Role::CheckBox, "crm");
    app.screenshot("cloud found");
    app.click_role(Role::CheckBox, "crm");
    app.click_role(Role::CheckBox, "shop");
    app.click("Add");
    app.until_label("2 data sources added");
    app.screenshot("cloud added");

    app.choose_in_menu(Role::TreeItem, "account", "Find More in This Account…");
    app.click("Find");
    app.until_label("Already here");
    app.screenshot("cloud again");
    app.key("escape");

    app.click_role(Role::TreeItem, "crm");
    app.choose_in_menu(Role::TreeItem, "crm", "Properties…");
    app.until_role(Role::TextInput, "User");
    app.screenshot("cloud properties");
    app.click_field("User");
    assert_eq!(app.copy_all(), "admin");
}
