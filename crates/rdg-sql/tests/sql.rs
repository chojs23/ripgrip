use rdg_sql::{Dialect, Expected, TokenKind, completion_context, single_table, split, statement_at, tokenize};

fn statements(text: &str, dialect: Dialect) -> Vec<&str> {
    split(text, dialect).into_iter().map(|s| &text[s.range]).collect()
}

/// Replaces `|` in `text` with the caret.
fn context(text: &str) -> rdg_sql::CompletionContext {
    let offset = text.find('|').expect("caret marker");
    completion_context(&text.replace('|', ""), offset, Dialect::Postgres)
}

#[test]
fn keywords_are_sorted_for_lookup() {
    assert!(rdg_sql::KEYWORDS.is_sorted());
}

#[test]
fn tokens_cover_the_whole_text() {
    let text = "SELECT 'naïve', \"열\", $$ body; $$, 1.5e-3 -- end\nFROM t /* open";
    let tokens = tokenize(text, Dialect::Postgres);
    let joined: String = tokens.iter().map(|t| &text[t.range()]).collect();
    assert_eq!(joined, text);
    assert_eq!(tokens.last().unwrap().kind, TokenKind::Comment);
}

#[test]
fn splits_a_script_around_literals_and_comments() {
    let script = "select ';' as a; -- not; here\nselect 2;\n\n/* ; */ select 3";
    assert_eq!(statements(script, Dialect::Postgres), ["select ';' as a", "select 2", "select 3"]);
}

#[test]
fn keeps_postgres_function_bodies_together() {
    let script = "create function f() returns int as $f$ begin return 1; end $f$ language plpgsql; select f();";
    assert_eq!(statements(script, Dialect::Postgres).len(), 2);
}

#[test]
fn keeps_sqlite_trigger_bodies_together() {
    let script = "create trigger t after insert on a begin update b set x = case when 1 then 2 end; delete from c; end; select 1;";
    assert_eq!(statements(script, Dialect::Sqlite).len(), 2);
}

#[test]
fn keeps_mysql_procedure_bodies_together() {
    let script =
        "create procedure p() begin if 1 then select 1; end if; case 1 when 1 then select 2; end case; end; select 3;";
    assert_eq!(statements(script, Dialect::Mysql).len(), 2);
}

#[test]
fn honours_the_mysql_delimiter_command() {
    let script = "DELIMITER //\ncreate procedure p() begin select 1; end//\nDELIMITER ;\nselect 2;";
    assert_eq!(statements(script, Dialect::Mysql), ["create procedure p() begin select 1; end", "select 2"]);
}

#[test]
fn finds_the_statement_at_the_caret() {
    let text = "select 1;\nselect 2;\n";
    let at = |offset| &text[statement_at(text, offset, Dialect::Sqlite).unwrap().range];
    assert_eq!(at(3), "select 1");
    assert_eq!(at(9), "select 1");
    assert_eq!(at(12), "select 2");
    assert_eq!(at(text.len()), "select 2");
}

#[test]
fn completes_tables_after_from_and_in_table_lists() {
    assert_eq!(context("select * from us|").expected, Expected::Relation);
    assert_eq!(context("select * from a, |").expected, Expected::Relation);
}

#[test]
fn completes_members_of_an_alias() {
    let context = context("select u.| from public.users u join orders as o on true");
    assert_eq!(context.expected, Expected::Member("u".into()));
    let labels: Vec<_> = context.relations.iter().map(|r| (r.name.as_str(), r.label())).collect();
    assert_eq!(labels, [("users", "u"), ("orders", "o")]);
}

#[test]
fn completes_expressions_with_the_tables_of_the_statement() {
    let context = context("with recent as (select 1) select na| from users; select 1 from other");
    assert_eq!(context.expected, Expected::Expression);
    assert_eq!(context.relations[0].name, "users");
    assert_eq!(context.relations.len(), 1);
    assert_eq!(context.ctes, ["recent"]);
}

#[test]
fn finds_the_single_table_of_a_query() {
    let sql = "select u.id, extract(year from born) from app.users as u where id in (select 1 from b) order by 1, 2";
    assert_eq!(single_table(sql, Dialect::Postgres).unwrap().name, "users");
}
