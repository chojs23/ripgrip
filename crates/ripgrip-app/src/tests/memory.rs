//! Which keys of Redis take the memory.

use super::*;

#[test]
#[ignore = "needs docker compose up"]
fn the_memory_of_keys_leads_to_the_keys() {
    let users = "EVAL \"for i = 1, 3000 do redis.call('SET', 'user:' .. i .. ':name', 'Ada', 'EX', 7200) end\" 0";
    let jobs = "EVAL \"for i = 1, 20000 do redis.call('RPUSH', 'jobs', 'a job with a name') end\" 0";
    let mut app = Driver::open_redis(25, &[users, jobs]);
    app.choose_in_menu(Role::TreeItem, "cache", "Analyze Memory");
    app.until_label("3,001 keys");
    app.until_cell("key", 0, "jobs");
    app.screenshot("largest keys");

    app.click("Name Patterns");
    app.until_cell("name", 1, "user:*:name");
    app.screenshot("name patterns");
    app.click_cell("name", 1, 1);
    app.click("Show Keys");
    app.until_cell("type", 0, "string");
    app.until("the pattern", |window| {
        let field =
            window.find_all_by_role(Role::TextInput).into_iter().find(|field| field.label() == Some("Find keys"));
        field.filter(|field| field.value() == Some("user:*:name"))
    });
}
