use ripgrip_sql::{
    Bound, Dialect, Edit, Expected, Letters, LineChange, Lines, LiveScript, Meaning, ParameterStyles, Place, Splitter,
    Style, TokenKind, completion_context, delete_lines, duplicate, folds, format, inspect, join_lines, meaning_at,
    move_lines, parameters, partiql, queries_at, redis_arguments, reverse_lines, single_table, sort_lines, split,
    split_part, statement_at, toggle_block_comment, toggle_case, toggle_comment, tokenize,
};

fn statements(text: &str, dialect: Dialect) -> Vec<&str> {
    split(text, dialect).into_iter().map(|s| &text[s.range]).collect()
}

/// Replaces `|` in `text` with the caret.
fn context(text: &str) -> ripgrip_sql::CompletionContext {
    let offset = text.find('|').expect("caret marker");
    completion_context(&text.replace('|', ""), offset, Dialect::Postgres)
}

#[test]
fn keywords_are_sorted_for_lookup() {
    assert!(ripgrip_sql::KEYWORDS.is_sorted());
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
fn reads_names_and_numbers_as_each_server_does() {
    let tokens = |text: &str, dialect| {
        let all = tokenize(text, dialect).into_iter().filter(|token| !token.is_trivia());
        all.map(|token| (token.kind, text[token.range()].to_owned())).collect::<Vec<_>>()
    };
    let token = |kind, text: &str| (kind, text.to_owned());
    let (name, number, dot) = (TokenKind::Ident, TokenKind::Number, token(TokenKind::Punct, "."));
    assert_eq!(
        tokens("codes.2fa 1st", Dialect::Mysql),
        [token(name, "codes"), dot, token(name, "2fa"), token(name, "1st")]
    );
    assert_eq!(tokens("1.5 .5 1e5 0x1F", Dialect::Mysql), ["1.5", ".5", "1e5", "0x1F"].map(|text| token(number, text)));
    let variables = ["@a.b", "@`c d`", r"@'it\'s'"];
    assert_eq!(tokens(&variables.join(" "), Dialect::Mysql), variables.map(|text| token(TokenKind::Param, text)));
    assert_eq!(tokens("1_000 0b101", Dialect::Postgres), ["1_000", "0b101"].map(|text| token(number, text)));
    assert_eq!(tokens("U&'\\0061'", Dialect::Postgres), [token(TokenKind::String, "U&'\\0061'")]);
}

#[test]
fn splits_a_script_around_literals_and_comments() {
    let script = "select ';' as a; -- not; here\nselect 2;\n\n/* ; */ select 3";
    assert_eq!(statements(script, Dialect::Postgres), ["select ';' as a", "select 2", "select 3"]);
}

#[test]
fn a_name_of_duckdb_can_stand_in_backticks() {
    assert_eq!(statements("select `a;b` from t; select 2", Dialect::DuckDb), ["select `a;b` from t", "select 2"]);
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
    let script =
        "create trigger t after insert on a begin insert into b values (new.end); delete from c; end; select 1;";
    assert_eq!(statements(script, Dialect::Sqlite).len(), 2);
}

#[test]
fn keeps_mysql_procedure_bodies_together() {
    let script =
        "create procedure p() begin if 1 then select 1; end if; case 1 when 1 then select 2; end case; end; select 3;";
    assert_eq!(statements(script, Dialect::Mysql).len(), 2);
}

#[test]
fn keeps_the_routines_of_a_mariadb_package_together() {
    let script = "create package a function f() returns int; end;
        create definer=\"root\"@\"%\" package body \"a\" as function f() return int as begin if 1 then return 1; end if; end; end;
        create database package; select 2;";
    assert_eq!(statements(script, Dialect::Mysql).len(), 4);
}

#[test]
fn takes_a_command_of_psql_as_one_line() {
    let script = "\\restrict abc\n\\ echo 안녕 \nselect 1;";
    assert_eq!(statements(script, Dialect::Postgres), ["\\ echo 안녕", "select 1"]);
}

#[test]
fn ends_a_table_whose_columns_have_the_names_of_other_things() {
    let script = "create table log (event int, begin int); drop table old;";
    assert_eq!(statements(script, Dialect::Mysql).len(), 2);
}

#[test]
fn keeps_the_commands_of_a_postgres_rule_together() {
    let script = "create rule r as on insert to a do also (insert into b values (1); delete from c); select 1;";
    assert_eq!(statements(script, Dialect::Postgres).len(), 2);
}

#[test]
fn honours_the_mysql_delimiter_command() {
    let script = "DELIMITER //\ncreate procedure p() begin select 1; end//\nDELIMITER ;\nselect 2;";
    assert_eq!(statements(script, Dialect::Mysql), ["create procedure p() begin select 1; end", "select 2"]);
}

#[test]
fn a_part_of_a_script_has_the_delimiter_from_above() {
    let script = "DELIMITER //\ncreate procedure p() begin select 1; end//\nselect 2//\n";
    let part = split_part(script, script.find("create").unwrap()..script.len(), Dialect::Mysql);
    let texts: Vec<&str> = part.into_iter().map(|statement| &script[statement.range]).collect();
    assert_eq!(texts, ["create procedure p() begin select 1; end", "select 2"]);
}

#[test]
fn ends_a_statement_of_sql_server_without_a_semicolon() {
    let script = "SELECT id, name
FROM customers
WHERE id IN (
    SELECT customer_id FROM orders)
UNION ALL
SELECT 1, CASE WHEN 1 = 1 THEN 'x' END

DELETE FROM orders
WITH recent AS (SELECT 1 AS id)
INSERT INTO log (id)
SELECT id FROM recent
UPDATE orders
SET total = 0
ALTER TABLE orders ADD note nvarchar(20)
DROP TABLE old
IF EXISTS (SELECT 1)
    PRINT N'yes';
ELSE
    PRINT 'no'
BEGIN TRANSACTION
COMMIT";
    let starts: Vec<String> = statements(script, Dialect::TSql)
        .into_iter()
        .map(|statement| statement.split_whitespace().take(2).collect::<Vec<_>>().join(" "))
        .collect();
    assert_eq!(
        starts,
        [
            "SELECT id,",
            "DELETE FROM",
            "WITH recent",
            "UPDATE orders",
            "ALTER TABLE",
            "DROP TABLE",
            "IF EXISTS",
            "BEGIN TRANSACTION",
            "COMMIT"
        ]
    );
}

#[test]
fn a_change_of_sql_server_does_not_belong_to_the_line_above_it() {
    for (above, below) in [
        ("ALTER TABLE a ALTER COLUMN x int NOT NULL", "DROP TABLE b"),
        ("ALTER SEQUENCE s RESTART WITH 1", "DROP TABLE b"),
        ("IF NOT EXISTS (SELECT 1 FROM a) RAISERROR('nothing', 16, 1)", "DELETE FROM b"),
        ("IF @@TRANCOUNT > 0 RETURN", "DELETE FROM b"),
        ("SET NOCOUNT ON", "TRUNCATE TABLE b"),
        ("SELECT * FROM a", "BULK INSERT b FROM 'x'"),
    ] {
        assert_eq!(statements(&format!("{above}\n{below}"), Dialect::TSql), [above, below]);
    }
    let whole = "ALTER TABLE dbo.a\nALTER COLUMN x int NOT NULL";
    assert_eq!(statements(whole, Dialect::TSql), [whole]);
}

#[test]
fn keeps_a_batch_of_sql_server_together_as_far_as_it_has_to() {
    let script = "DECLARE @from date = '2026-01-01';
SELECT @from;
SELECT @@ROWCOUNT;
SELECT count(*) FROM [my]]orders;] WHERE placed > @from;
SELECT 1;
go
CREATE OR ALTER PROCEDURE p @id int AS
SET NOCOUNT ON;
SELECT @id;
GO
CREATE TRIGGER t ON orders AFTER INSERT, UPDATE AS BEGIN SELECT 1; BEGIN TRY SELECT 2 END TRY BEGIN CATCH END CATCH END
SELECT 3";
    let found = statements(script, Dialect::TSql);
    let ends: Vec<&str> = found.iter().map(|statement| statement.lines().last().unwrap()).collect();
    assert_eq!(found.len(), 5, "{found:#?}");
    assert_eq!(ends[..3], ["SELECT count(*) FROM [my]]orders;] WHERE placed > @from", "SELECT 1", "SELECT @id;"]);
    assert_eq!(ends[4], "SELECT 3");
}

#[test]
fn the_wish_to_repeat_a_batch_is_a_statement_of_its_own() {
    let script = "SELECT 1\nGO 1\nDECLARE @x int = 2;\nSELECT @x\ngo 30\nSELECT 3\nGO -- 5\nSELECT 4";
    let expected = ["SELECT 1", "DECLARE @x int = 2;\nSELECT @x", "go 30", "SELECT 3", "SELECT 4"];
    assert_eq!(statements(script, Dialect::TSql), expected);
    assert_eq!(expected.map(ripgrip_sql::tsql::is_repeat), [false, false, true, false, false]);
}

#[test]
fn finds_what_changes_a_server_that_should_only_be_read() {
    let change = |sql: &str| ripgrip_sql::tsql::change(sql).map(|range| sql[range].to_owned());
    for sql in ["SELECT [delete], 'drop' FROM t -- insert", "EXEC sys.sp_helptext 'v'", "sp_who2", "FETCH c INTO @x"] {
        assert_eq!(change(sql), None, "{sql}");
    }
    for (sql, word) in [
        ("SELECT * INTO copy FROM t", "INTO"),
        ("DECLARE @x int = 1; delete t WHERE id = @x", "delete"),
        ("EXEC clean_up", "EXEC"),
        ("dbo.clean_up 5", "dbo"),
        ("WITH a AS (SELECT 1 AS b) UPDATE t SET c = 1", "UPDATE"),
        // The server takes all of these as the end of a word, a comment and a number.
        ("SELECT 1 AS a\u{a0}DELETE\u{3000}t", "DELETE"),
        ("SELECT 1 -- all\rDELETE t", "DELETE"),
        ("SELECT 1eDELETE t", "DELETE"),
        ("ENABLE TRIGGER a ON t", "ENABLE"),
    ] {
        assert_eq!(change(sql).as_deref(), Some(word), "{sql}");
    }
}

#[test]
fn ends_a_statement_at_a_delimiter_next_to_a_word() {
    let script = "DELIMITER $$\ncreate procedure p() begin select 1; end$$\nselect 2$$";
    assert_eq!(statements(script, Dialect::Mysql), ["create procedure p() begin select 1; end", "select 2"]);
}

#[test]
fn a_script_stays_cut_while_it_changes() {
    let mut text = "select 1;\nselect 'a', ${id};\nDELIMITER //\nselect 3; select 4//\nselect 5".to_owned();
    let mut script = LiveScript::new(Dialect::Mysql, ParameterStyles::new("${name}"));
    script.update(text.clone());
    // A quote that is not closed yet, two statements in one, another delimiter, and all of it back.
    let changes = [("'a'", "'a"), ("'a", "'a'"), ("1;", "1"), ("//\nselect 3", ";;\nselect 3"), ("4//", "4;;")];
    for (old, new) in changes {
        text = text.replacen(old, new, 1);
        script.update(text.clone());
        let found: Vec<_> = script.statements().map(|range| &script.text()[range]).collect();
        assert_eq!(found, statements(&text.replace("${id}", ":____"), Dialect::Mysql), "after {old} became {new}");
    }
    let around = script.around(text.find("4").unwrap());
    assert_eq!(around.text.trim(), "select 3; select 4;");

    let mut text = "select 0\ngo\ndeclare @a int;\nselect 1;\nselect 2;\nselect 3".to_owned();
    script.read_as(Dialect::TSql, ParameterStyles::default());
    // The first use of a variable in the last statement, and none again.
    for (old, new) in [("0", "00"), ("3", "@a"), ("2", "@@spid"), ("@a\0", "5\0")] {
        text = (text + "\0").replacen(old, new, 1).replace('\0', "");
        script.update(text.clone());
        let found: Vec<_> = script.statements().map(|range| &script.text()[range]).collect();
        assert_eq!(found, statements(&text, Dialect::TSql), "after {old} became {new}");
    }
}

#[test]
fn splits_a_script_that_comes_in_pieces() {
    let script = "/*!40101 SET NAMES utf8 */;\nDELIMITER ;;\ncreate procedure p() begin select ';;'; end;;\nselect 2;;";
    for size in 1..script.len() {
        let (mut splitter, mut text, mut found) = (Splitter::new(Dialect::Mysql), String::new(), Vec::new());
        for start in (0..script.len()).step_by(size) {
            let end = script.len().min(start + size);
            text += &script[start..end];
            let (statements, rest) = splitter.split(&text, end == script.len());
            found.extend(statements.into_iter().map(|statement| text[statement.range].to_owned()));
            text.drain(..rest);
        }
        let procedure = "create procedure p() begin select ';;'; end";
        assert_eq!(found, ["/*!40101 SET NAMES utf8 */", procedure, "select 2"], "pieces of {size}");
    }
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
fn finds_the_queries_around_the_caret() {
    let around = |marked: &str| -> Vec<String> {
        let text = marked.replace('|', "");
        let queries = queries_at(&text, marked.find('|').unwrap(), Dialect::Postgres);
        queries.into_iter().map(|query| text[query].to_owned()).collect()
    };
    let none: [&str; 0] = [];
    assert_eq!(
        around("SELECT * FROM (SELECT a FROM t WHERE a IN (|SELECT b FROM u)) x"),
        ["SELECT b FROM u", "SELECT a FROM t WHERE a IN (SELECT b FROM u)"]
    );
    assert_eq!(around("SELECT * FROM (SELECT 1)| x"), none);
    assert_eq!(around("WITH a AS (SELECT |1) SELECT * FROM a"), ["SELECT 1"]);
    assert_eq!(around("SELECT 1 UNION ALL SELECT |2 ORDER BY 1"), ["SELECT 2"]);
    assert_eq!(around("INSERT INTO t (a) SELECT |1"), ["SELECT 1"]);
    assert_eq!(around("INSERT INTO t (a) SELECT 1|"), none);
    assert_eq!(around("WITH a AS (SELECT 1) INSERT INTO t SELECT |* FROM a"), none);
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

#[test]
fn finds_the_parameters_of_each_dialect() {
    let styles = ParameterStyles::default();
    let names = |sql, dialect| parameters(sql, dialect, &styles).into_iter().map(|p| p.name).collect::<Vec<_>>();
    let sql = "select list[1:2], a::text, '10:30', :from, $1 from t where b=:to";
    assert_eq!(names(sql, Dialect::Postgres), [":from", "$1", ":to"]);
    let sql = "create temp table a as select list[(1):n] from b where c = :c";
    assert_eq!(names(sql, Dialect::Postgres), [":c"]);
    assert_eq!(names("select @x, ? from t where a = :a and b = ?", Dialect::Mysql), ["?", ":a", "?"]);
    assert_eq!(names("select ?1, $b, @c, ?", Dialect::Sqlite), ["?1", "$b", "@c", "?"]);
}

#[test]
fn puts_values_in_the_place_of_parameters() {
    let sql = "select a-:n from t limit:n offset x";
    let found = parameters(sql, Dialect::Mysql, &ParameterStyles::default());
    let bound = Bound::new(sql, &found, &["-5".into(), "10".into()]);
    assert_eq!(bound.sql, "select a- -5 from t limit 10 offset x");
    assert_eq!(bound.original_offset(bound.sql.find('x').unwrap()), sql.find('x').unwrap());
}

#[test]
fn finds_and_keeps_the_parameters_of_templates() {
    let styles = ParameterStyles::new("${name} {{name}} %(name)s");
    let sql = "select '%${word}%', a from ${schema}.logs_{{year}} /* ${no} */ where id=%(id)s and at>{{ from-date }}";
    let found = parameters(sql, Dialect::Postgres, &styles);
    let places: Vec<_> = found.iter().map(|parameter| (&*parameter.name, parameter.place)).collect();
    let expected = [
        ("${word}", Place::Quoted('\'')),
        ("${schema}", Place::Name),
        ("{{year}}", Place::Name),
        ("%(id)s", Place::Alone),
        ("{{from-date}}", Place::Alone),
    ];
    assert_eq!(places, expected);

    let hidden = styles.hide(sql, Dialect::Postgres);
    let edit = format(&hidden.text, 0..0, Dialect::Postgres, Style::default()).unwrap();
    let expected = "\
SELECT '%${word}%', a
FROM ${schema}.logs_{{year}} /* ${no} */
WHERE id = %(id)s AND at > {{ from-date }}";
    assert_eq!(hidden.restore(edit.range, &edit.text), expected);
}

fn formatted(sql: &str, dialect: Dialect) -> String {
    format(sql, 0..0, dialect, Style::default()).unwrap().text
}

#[test]
fn formats_a_query_with_a_line_per_clause() {
    let sql = "with big as (select id from orders where total>100) select o.id, count(*) as items, \
               case when o.status='new' then 'just arrived' else 'on its way' end as state, (a).b::text \
               from orders o left join items i on i.order_id=o.id where o.id in (select id from big) \
               and o.made between '2026-01-01' and now() order by 1 limit 10 offset 5";
    let expected = "\
WITH big AS (
    SELECT id
    FROM orders
    WHERE total > 100
)
SELECT o.id,
       count(*) AS items,
       CASE WHEN o.status = 'new' THEN 'just arrived' ELSE 'on its way' END AS state,
       (a).b::text
FROM orders o
    LEFT JOIN items i ON i.order_id = o.id
WHERE o.id IN (SELECT id FROM big) AND o.made BETWEEN '2026-01-01' AND now()
ORDER BY 1
LIMIT 10 OFFSET 5";
    assert_eq!(formatted(sql, Dialect::Postgres), expected);
    assert_eq!(formatted(expected, Dialect::Postgres), expected);
}

#[test]
fn formats_the_columns_of_a_new_table() {
    let sql = "create table t(id int primary key, price numeric(8,2) default 0, check(price>=0))";
    let expected = "\
CREATE TABLE t (
    id int PRIMARY KEY,
    price numeric(8, 2) DEFAULT 0,
    CHECK (price >= 0)
)";
    assert_eq!(formatted(sql, Dialect::Postgres), expected);
}

#[test]
fn formatting_aligns_an_alias_that_touches_its_value() {
    let style = Style { align_aliases: true, lists: Lines::Always, ..Style::default() };
    let edit = format("select 'one'as a, 22 as b", 0..0, Dialect::Postgres, style).unwrap();
    assert_eq!(edit.text, "SELECT 'one' AS a,\n       22    AS b");
}

#[test]
fn formatting_keeps_the_letters_of_names_that_are_words_of_sql() {
    let sql = "with temp as (select id, 1 as end from customers) select view.offset, offset from temp \
               join view on temp.id = view.id order by offset limit 1";
    let expected = "\
WITH temp AS (
    SELECT id, 1 AS end
    FROM customers
)
SELECT view.offset, offset
FROM temp
    JOIN view ON temp.id = view.id
ORDER BY offset
LIMIT 1";
    assert_eq!(formatted(sql, Dialect::Mysql), expected);
    for (sql, expected) in [
        ("update filter set a = 1", "UPDATE filter\nSET a = 1"),
        ("select 1 from a, filter where a.id > 1", "SELECT 1\nFROM a, filter\nWHERE a.id > 1"),
        ("create table b like filter", "CREATE TABLE b LIKE filter"),
    ] {
        assert_eq!(formatted(sql, Dialect::Mysql), expected);
    }
}

#[test]
fn formatting_keeps_an_operator_with_a_sign_in_one_piece() {
    let sql = "select a<->b, a<-1, a=-1, a <#> b from t order by v <-> '[1,2]'";
    let expected = "SELECT a<->b, a < -1, a = -1, a <#> b\nFROM t\nORDER BY v <-> '[1,2]'";
    assert_eq!(formatted(sql, Dialect::Postgres), expected);
}

#[test]
fn formatting_keeps_comments_in_their_place() {
    let sql = "select a, -- first\n b from t # the table\n/* only\n new */ where x=1; -- done";
    let expected = "\
SELECT a, -- first
       b
FROM t # the table
/* only
 new */
WHERE x = 1";
    assert_eq!(formatted(sql, Dialect::Mysql), expected);
    // The second comment belongs to what follows it, not to the end of the line before.
    let expected = "SELECT a, -- first\n       /* second */ b\nFROM t";
    assert_eq!(formatted("select a -- first\n, /* second */ b from t", Dialect::Mysql), expected);
}

#[test]
fn comments_lines_out_and_in_again() {
    let toggled = |text: &str| changed(text, |text, selections| toggle_comment(text, selections, Dialect::Postgres));
    let (plain, commented) = ("[select a,\n  b\n\nfrom t]", "[-- select a,\n--   b\n\n-- from t]");
    assert_eq!((toggled(plain), toggled(commented)), (commented.into(), plain.into()));
}

#[test]
fn warns_about_writes_to_every_row() {
    let risky = |sql: &str, dialect| {
        let warnings = inspect(sql, dialect).into_iter().filter(|warning| warning.is_risky);
        warnings.map(|warning| sql[warning.range].to_owned()).collect::<Vec<_>>()
    };
    let script = "DELETE FROM a WHERE id = 1; DELETE FROM shop.b RETURNING id; UPDATE c SET x = (SELECT 1 WHERE true);\n\
                  WITH old AS (DELETE FROM d RETURNING *) SELECT * FROM old WHERE id = 1;\n\
                  SELECT * FROM e FOR UPDATE; CREATE TABLE f (g int REFERENCES g ON DELETE CASCADE)";
    assert_eq!(risky(script, Dialect::Postgres), ["DELETE FROM shop.b", "UPDATE c", "DELETE FROM d"]);
    let limited = "UPDATE a JOIN b ON a.id = b.id SET a.x = 1; DELETE FROM a ORDER BY id LIMIT 5";
    assert!(risky(limited, Dialect::Mysql).is_empty());
    // `FROM` can be missing, or come after the name.
    let short = "DELETE a; DELETE b WHERE id = 1; DELETE c FROM shop.b AS c; DELETE TOP (5) FROM d";
    assert_eq!(risky(short, Dialect::TSql), ["DELETE a", "DELETE c"]);
    assert_eq!(risky("DELETE QUICK FROM a; EXPLAIN ANALYZE UPDATE b SET x = 1", Dialect::Mysql).len(), 2);
    // A table can have the name of a word that MySQL knows in front of one.
    let named = "DELETE FROM quick; UPDATE quick SET a = 1; DELETE FROM quick WHERE a = 1";
    for dialect in [Dialect::Postgres, Dialect::Mysql] {
        assert_eq!(risky(named, dialect), ["DELETE FROM quick", "UPDATE quick"]);
    }
    assert_eq!(
        risky("UPDATE ONLY a SET b = 1; DELETE FROM ONLY a", Dialect::Postgres),
        ["UPDATE ONLY a", "DELETE FROM ONLY a"]
    );
    assert_eq!(
        risky("UPDATE IGNORE a SET b = 1; DELETE IGNORE FROM a", Dialect::Mysql),
        ["UPDATE IGNORE a", "DELETE IGNORE FROM a"]
    );
    assert_eq!(
        risky("UPDATE OR IGNORE a SET b = 1; UPDATE ignore SET b = 1", Dialect::Sqlite),
        ["UPDATE OR IGNORE a", "UPDATE ignore"]
    );
    // The name of a table can be a keyword elsewhere.
    for dialect in [Dialect::Postgres, Dialect::Mysql] {
        let named = "UPDATE filter SET a = 1; UPDATE offset o SET a = 1; UPDATE offset SET a = 1 WHERE b = 2";
        assert_eq!(risky(named, dialect), ["UPDATE filter", "UPDATE offset o"]);
    }
    let in_parentheses = "UPDATE ONLY (a) SET b = 1; UPDATE ONLY (a) SET b = 1 WHERE c = 2";
    assert_eq!(risky(in_parentheses, Dialect::Postgres), ["UPDATE ONLY (a"]);
}

#[test]
fn warns_about_comparisons_with_null() {
    let sql = "UPDATE t SET a = NULL, b = (SELECT c FROM u WHERE d <> NULL) WHERE (e = NULL OR f = 1)";
    let warnings = inspect(sql, Dialect::Postgres);
    assert_eq!(warnings.iter().map(|w| &sql[w.range.clone()]).collect::<Vec<_>>(), ["<> NULL", "= NULL"]);
    assert!(warnings[1].message.ends_with("Use IS NULL."));
}

#[test]
fn tells_what_a_name_stands_for() {
    // The caret is at `|`, and the answer names the text that is meant.
    let meaning = |marked: &str| {
        let offset = marked.find('|').unwrap();
        let text = marked.replace('|', "");
        let (name, meaning) = meaning_at(&text, offset, Dialect::Postgres).unwrap();
        let meaning = match meaning {
            Meaning::Local(range) => format!("defined in '{}'", &text[range.start.saturating_sub(7)..range.end]),
            Meaning::Relation { schema, name } => format!("relation {}{name}", schema.map_or("".into(), |s| s + ".")),
            Meaning::Column { name, relations } => {
                let relations: Vec<_> = relations.into_iter().map(|relation| relation.name).collect();
                format!("column {name} of {}", relations.join(" or "))
            }
            Meaning::Routine { name, .. } => format!("routine {name}"),
        };
        format!("{}: {meaning}", &text[name])
    };
    assert_eq!(meaning("SELECT * FROM shop.ord|ers o"), "orders: relation shop.orders");
    assert_eq!(meaning("SELECT o|.id FROM orders o"), "o: defined in 'orders o'");
    assert_eq!(meaning("SELECT o.id FROM orders o|"), "o: relation orders");
    assert_eq!(meaning("SELECT o.to|tal FROM orders o, customers c"), "total: column total of orders");
    assert_eq!(meaning("SELECT |email FROM orders o, customers c"), "email: column email of orders or customers");
    assert_eq!(meaning("WITH big AS (SELECT 1) SELECT * FROM b|ig"), "big: defined in 'WITH big'");
    assert_eq!(meaning("INSERT INTO orders (no|te) VALUES (1)"), "note: column note of orders");
    assert_eq!(meaning("SELECT refresh_|totals(1)"), "refresh_totals: routine refresh_totals");
}

#[test]
fn redis_commands_are_known_by_their_sorted_names() {
    assert!(ripgrip_sql::REDIS_COMMANDS.is_sorted_by_key(|command| command.name));
}

#[test]
fn a_line_is_a_redis_command() {
    let script = "# a note\nGET user:1#x\n\nEVAL \"return 1\n  + 1\" 0\n  config get maxmemory  ";
    let expected = ["GET user:1#x", "EVAL \"return 1\n  + 1\" 0", "config get maxmemory"];
    assert_eq!(statements(script, Dialect::Redis), expected);

    let keywords = tokenize(script, Dialect::Redis).into_iter().filter(|token| token.kind == TokenKind::Keyword);
    assert_eq!(keywords.map(|token| &script[token.range()]).collect::<Vec<_>>(), ["GET", "EVAL", "config", "get"]);
    let commented = changed("[GET a]", |text, selections| toggle_comment(text, selections, Dialect::Redis));
    assert_eq!(commented, "[# GET a]");
}

#[test]
fn takes_a_redis_command_apart_like_redis_cli() {
    let arguments = redis_arguments(r#"SET "a \"b\"\x00\xff\n" 'it\'s \n' 열 "" c"d e""#).unwrap();
    let expected: [&[u8]; 6] = [b"SET", b"a \"b\"\0\xff\n", b"it's \\n", "열".as_bytes(), b"", b"cd e"];
    assert_eq!(arguments, expected);
    assert_eq!(redis_arguments("GET \"a").unwrap_err().offset, 4);
}

#[test]
fn warns_about_redis_commands_that_hurt_everybody() {
    let warnings = inspect("GET a\nkeys *\nFLUSHDB", Dialect::Redis);
    assert_eq!(warnings.iter().map(|warning| warning.range.clone()).collect::<Vec<_>>(), [6..10, 13..20]);
    assert!(warnings.iter().all(|warning| warning.is_risky));
}

#[test]
fn reads_statements_of_dynamodb() {
    let sql =
        "SELECT id, \"info\".rating -- the best\nFROM \"my-table\".\"by-year\" WHERE years = {'a':true, 'b':[1, 2]};";
    let reading = partiql::reading(sql).unwrap();
    assert_eq!((reading.table.as_str(), reading.has_condition), ("my-table", true));
    assert_eq!(reading.names, ["id", "info", "rating"]);
    assert!(parameters(sql, Dialect::PartiQl, &ParameterStyles::default()).is_empty());

    let sent = partiql::without_comments("SELECT * FROM t /* all */ WHERE a = '--b'; -- end");
    assert_eq!(sent, "SELECT * FROM t   WHERE a = '--b'");
}

#[test]
fn finds_what_can_be_folded() {
    let hidden = |text: &str| -> Vec<(usize, usize)> {
        folds(text, Dialect::Mysql).into_iter().map(|fold| (fold.start, fold.end)).collect()
    };
    let query = "SELECT 1;\nSELECT a\nFROM (\n    SELECT 1 AS a\n    LIMIT 1\n) b;\nSELECT 2;";
    assert_eq!(hidden(query), [(1, 6), (2, 5)]);
    let notes =
        "-- one\n-- two\nSELECT 1; -- three\n/*\n four\n*/\n-- region totals\nSELECT 2;\n\nSELECT 3;\n-- endregion";
    assert_eq!(hidden(notes), [(0, 2), (3, 5), (6, 11)]);
    let routine =
        "CREATE PROCEDURE p()\nBEGIN\n  IF a THEN\n    SELECT CASE\n      WHEN b THEN 1\n    END;\n  END IF;\nEND";
    assert_eq!(hidden(routine), [(0, 8), (1, 7), (2, 6), (3, 5)]);
}

#[test]
fn shows_the_body_of_a_function_as_sql() {
    let mut script = LiveScript::new(Dialect::Postgres, ParameterStyles::default());
    script.update("CREATE FUNCTION f() RETURNS int LANGUAGE plpgsql AS $$ BEGIN PERFORM g('a'); END $$;".into());
    let whole = 0..script.source().len();
    let shown = script.tokens(&whole).filter(|token| !token.is_trivia());
    let body: Vec<_> = shown.map(|token| (&script.source()[token.range()], token.kind)).skip(10).collect();
    use TokenKind::{Ident, Keyword, String};
    let expected = [("$$", String), ("BEGIN", Keyword), ("PERFORM", Keyword), ("g", Ident)];
    assert_eq!(body[..4], expected);
    assert!(body.contains(&("'a'", String)));
}

#[test]
fn formats_in_the_style_of_the_user() {
    let sql = "select a, b from t where x in (select y from u) and z = 1";
    let formatted = |style: Style| format(sql, 0..0, Dialect::Postgres, style).unwrap().text;
    assert_eq!(
        formatted(Style { keywords: Letters::Lower, indent: 2, width: 24, ..Style::default() }),
        "select a, b\nfrom t\nwhere x in (\n  select y\n  from u\n)\n  and z = 1"
    );
    assert_eq!(
        formatted(Style { width: 200, ..Style::default() }),
        "SELECT a, b\nFROM t\nWHERE x IN (SELECT y FROM u) AND z = 1"
    );

    let sql = "select a.id, count(*) as items, -- how many\ncast(max(a.made) as date) as latest from a join b \
               on b.id=a.id and b.x=1;\nselect   1; -- @formatter:off\nselect   2;";
    let formatted = |style: Style| format(sql, 0..0, Dialect::Postgres, style).unwrap().text;
    let style = Style { lists: Lines::Always, on_below: true, align_aliases: true, ..Style::default() };
    let below = Style {
        starts_below: true,
        indent_joins: false,
        types: Letters::Upper,
        functions: Letters::Upper,
        blank_lines: Some(1),
        ..style
    };
    let expected = "\
SELECT
    a.id,
    COUNT(*)                  AS items, -- how many
    CAST(MAX(a.made) AS DATE) AS latest
FROM a
JOIN b
    ON b.id = a.id AND b.x = 1;

SELECT 1; -- @formatter:off
select   2";
    assert_eq!(formatted(below), expected);
    let first = Style { commas_first: true, operators_last: true, conditions: Lines::Always, ..style };
    let expected = "\
SELECT a.id
     , count(*)                  AS items -- how many
     , CAST(max(a.made) AS date) AS latest
FROM a
    JOIN b
        ON b.id = a.id AND
           b.x = 1;
SELECT 1; -- @formatter:off
select   2";
    assert_eq!(formatted(first), expected);
    // The value of the second name is not there yet.
    let half = format("select id as a, , as total from t", 0..0, Dialect::Postgres, style).unwrap().text;
    assert_eq!(half, "SELECT id AS a,\n       ,\n       AS total\nFROM t");
}

#[test]
fn formats_changes_of_a_table_and_other_definitions() {
    let sql = "alter table orders add column note text default 'x', drop column old;\n\
               create unique index if not exists orders_customer_idx on orders(customer_id, created_at desc) where total>0 \
               and note is null;\n\
               create type mood as enum('sad','happy');\n\
               grant select,insert on orders to reader;";
    let expected = "\
ALTER TABLE orders
    ADD COLUMN note text DEFAULT 'x',
    DROP COLUMN old;
CREATE UNIQUE INDEX IF NOT EXISTS orders_customer_idx
    ON orders (customer_id, created_at DESC)
    WHERE total > 0 AND note IS NULL;
CREATE TYPE mood AS ENUM ('sad', 'happy');
GRANT SELECT, INSERT ON orders TO reader";
    assert_eq!(formatted(sql, Dialect::Postgres), expected);
}

#[test]
fn formats_a_function_of_postgres() {
    let sql = "create function total(customer int) returns numeric language plpgsql as $$ declare line record; sum numeric:=0; \
               begin for line in select price from items i where i.customer_id=customer loop\n\n-- a gift\n\
               continue when line.price=0; sum:=sum+line.price; end loop; if sum>100 then return sum*0.9; else return sum; \
               end if; exception when others then raise notice 'no total for %',customer; return null; end $$";
    let expected = "\
CREATE FUNCTION total(customer int) RETURNS numeric LANGUAGE plpgsql AS $$
DECLARE
    line record;
    sum numeric := 0;
BEGIN
    FOR line IN SELECT price FROM items i WHERE i.customer_id = customer LOOP
        -- a gift
        CONTINUE WHEN line.price = 0;
        sum := sum + line.price;
    END LOOP;
    IF sum > 100 THEN
        RETURN sum * 0.9;
    ELSE
        RETURN sum;
    END IF;
EXCEPTION
    WHEN others THEN
        RAISE NOTICE 'no total for %', customer;
        RETURN NULL;
END
$$";
    assert_eq!(formatted(sql, Dialect::Postgres), expected);
}

#[test]
fn formats_a_procedure_of_mysql() {
    let sql = "create procedure close_day(in p_day date) begin declare id int; declare done int default 0; \
               declare c cursor for select o.id from orders o; declare continue handler for not found set done=1; open c; \
               walk: loop fetch c into id; if done then leave walk; end if; update orders set closed=1; end loop walk; end";
    let expected = "\
CREATE PROCEDURE close_day(IN p_day date)
BEGIN
    DECLARE id int;
    DECLARE done int DEFAULT 0;
    DECLARE c CURSOR FOR SELECT o.id FROM orders o;
    DECLARE CONTINUE HANDLER FOR NOT FOUND SET done = 1;
    OPEN c;
    walk: LOOP
        FETCH c INTO id;
        IF done THEN
            LEAVE walk;
        END IF;
        UPDATE orders
        SET closed = 1;
    END LOOP walk;
END";
    assert_eq!(formatted(sql, Dialect::Mysql), expected);
}

#[test]
fn formats_a_procedure_of_sql_server() {
    let sql = "create procedure dbo.close_day @day date as set nocount on begin try if @day is null print 'no day' \
               else begin update dbo.orders set closed=1 where day=@day end commit end try begin catch throw; end catch";
    let expected = "\
CREATE PROCEDURE dbo.close_day @day date
AS
SET NOCOUNT ON
BEGIN TRY
    IF @day IS NULL
        PRINT 'no day'
    ELSE
    BEGIN
        UPDATE dbo.orders
        SET closed = 1
        WHERE day = @day
    END
    COMMIT
END TRY
BEGIN CATCH
    THROW;
END CATCH";
    assert_eq!(formatted(sql, Dialect::TSql), expected);
}

/// Names have capitals in the middle, so that a changed one is found. Some of them are words of SQL.
const MANY_STATEMENTS: &[(Dialect, &str)] = &[
    (
        Dialect::Postgres,
        "alter table only shop.Orders add column noTe text default 'x', drop column if exists oFfset cascade, \
         alter column Total type numeric(10,2) using Total::numeric, add constraint Fk foreign key(cId) \
         references Customers(iD) on delete cascade on update set null, rename to eVent",
    ),
    (
        Dialect::Postgres,
        "create unique index concurrently if not exists Orders_i on shop.Orders using btree(lower(eMail), \
         createdAt desc nulls last) include(Total) with(fillfactor=70) where Total>-1 and noTe is not null",
    ),
    (
        Dialect::Postgres,
        "create sequence if not exists shop.S as bigint increment by -5 minvalue 1 no cycle owned by A.b",
    ),
    (Dialect::Postgres, "create type shop.Mood as enum('sad','ok'); create type Place as(xX int, yY numeric(4,1)[])"),
    (
        Dialect::Postgres,
        "grant select(aA,bB),insert on table shop.Orders,\"Items\" to Reader,\"Writer\" with grant option",
    ),
    (
        Dialect::Postgres,
        "create constraint trigger Touch after insert or update of Total,noTe on Orders deferrable initially deferred \
         for each row when(new.Total is distinct from old.Total) execute function Touch('a','b')",
    ),
    (
        Dialect::Postgres,
        "create or replace function shop.Totals(pId int, out Total numeric, variadic rEst text[] default '{}') \
         returns numeric language plpgsql stable set search_path=shop as $body$ <<oUter>> declare rOw record; \
         rOws int:=0; vName Customers.Name%type; cUr cursor(k int) for select 1 from A where b=k;\n\n begin \
         for rOw in select A.iD from A join B on B.x=A.x where A.y=pId loop continue when rOw.iD is null; \
         update A set x=case when y=1 then 2 else 3 end where iD=rOw.iD; end loop; \
         if rOws=0 and Total is null then return 0; elsif rOws>1 then raise notice 'n: % %',rOws,-1; \
         else for i in reverse 10..1 loop perform F(i); end loop; end if; \
         case rOws when 1,2 then null; else rOws:=rOws- -1; end case; \
         begin insert into Log(aA) values(1); exception when unique_violation or others then raise; end; \
         while rOws>0 loop exit oUter when rOws=5; end loop; execute format('select %I','a') into strict Total using pId; \
         create temp table T(aA int,fIlter text) on commit drop; return query select 1; end oUter; $body$ cost 5",
    ),
    (
        Dialect::Postgres,
        "do $$ begin perform 1; end $$; create function Add(aA int) returns int as 'select aA+1' language sql",
    ),
    (
        Dialect::Mysql,
        "alter table Orders add column noTe varchar(20) character set utf8mb4 comment 'n' after Total, \
         change cOmment aFter text first, add key K(noTe(10),oFfset), algorithm=inplace, rename to eVent",
    ),
    (
        Dialect::Mysql,
        "create definer=`Root`@`%` procedure Shop.closeDay(in pDay date, out cLosed int) reads sql data \
         sql security invoker comment 'c' begin declare dOne, X int default 0; declare C cursor for select iD from \
         Orders where Day=pDay; declare continue handler for not found set dOne=true; declare exit handler for \
         sqlexception, sqlstate '23000' begin rollback; resignal; end; start transaction; open C; \
         lInes: loop fetch C into X; if dOne then leave lInes; elseif X=2 then update Orders o set o.cLosed=1 \
         where iD=X; else delete from T where iD=-1; end if; end loop lInes; repeat set X=X+1; until X>5 end repeat; \
         while X>0 do set X=X-1, @aB:=2; end while; case X when 1 then select if(X,1,2) from T; else begin end; end case; \
         call Other(1,X); commit; end",
    ),
    (
        Dialect::Mysql,
        "create trigger T before insert on Orders for each row follows U set new.aA=1, new.bB=if(new.x,1,2)",
    ),
    (Dialect::Mysql, "create event E on schedule every 1 day starts '2026-01-01' do begin delete from Log; end"),
    (
        Dialect::Mysql,
        "create function F(aA int) returns varchar(20) charset utf8mb4 deterministic return concat(aA,'x')",
    ),
    (
        Dialect::Sqlite,
        "create trigger if not exists T after update of aA on Orders when new.aA>1 begin insert into Log(aA) \
         select new.aA from B; update Orders set aA=1 where iD=new.iD; end",
    ),
    (
        Dialect::TSql,
        "create or alter procedure dbo.closeDay @Day date, @Force bit=0, @Closed int output with recompile as \
         set nocount on; declare @iD int, @Name nvarchar(5)=N'x' declare @T table(iD int, naMe nvarchar(10)); \
         begin try begin tran while @iD<3 begin if @iD=1 and exists(select 1 from T) print 'big' else if @iD=2 begin \
         select 1 end else delete from T where iD=@iD update o set o.aA=1 from Orders o where o.iD=@iD end \
         ;with aA as(select 1 as xX) select * from aA merge into T using S on T.iD=S.iD when matched then update \
         set T.aA=S.aA when not matched then insert(iD) values(S.iD); exec @iD=dbo.Other @aA=1, @bB=@Name output \
         commit end try begin catch if @@trancount>0 rollback; throw; end catch\n rEtry: goto rEtry return 0",
    ),
    (
        Dialect::TSql,
        "create function dbo.F(@aA int) returns @R table(iD int) as begin insert @R select @aA-1 return end",
    ),
    (
        Dialect::TSql,
        "create trigger dbo.T on dbo.Orders after insert,update as if update(Total) select 1 else select 2",
    ),
    (Dialect::TSql, "declare @aA int=1 if @aA>-1 begin select @aA end else begin select 2; end print 'x'"),
    (
        Dialect::TSql,
        "alter table dbo.Orders with check add constraint Fk foreign key(cId) references dbo.Customers(iD) on delete \
         cascade\ncreate nonclustered index I on dbo.Orders(cId asc) include(Total)\ngrant select on schema::Dbo to Bob",
    ),
];

#[test]
fn formatting_changes_only_blanks_and_the_letters_of_keywords() {
    /// All but the blanks, also of what is in the body of a function. A comma can move to the other side of a comment.
    fn read(text: &str, dialect: Dialect) -> [Vec<String>; 2] {
        let mut parts = [Vec::new(), Vec::new()];
        for token in tokenize(text, dialect).into_iter().filter(|token| token.kind != TokenKind::Whitespace) {
            let part = &text[token.range()];
            let is_name = part.chars().skip(1).any(char::is_uppercase) && part.chars().any(char::is_lowercase);
            match token.kind {
                TokenKind::String if part.starts_with('$') && part.matches('$').count() > 3 => {
                    let inside = part.split_once('$').and_then(|(_, rest)| rest.split_once('$')).unwrap().1;
                    let inside = inside.rsplitn(3, '$').last().unwrap();
                    parts.iter_mut().zip(read(inside, dialect)).for_each(|(all, inner)| all.extend(inner));
                }
                TokenKind::String if part.starts_with('\'') && part.to_lowercase().contains("select") => {
                    parts[0].extend(read(part.trim_matches('\''), dialect)[0].clone());
                }
                TokenKind::Comment => parts[1].push(part.trim_end().to_owned()),
                TokenKind::Keyword | TokenKind::Ident if !is_name => parts[0].push(part.to_uppercase()),
                _ => parts[0].push(part.to_owned()),
            }
        }
        parts
    }
    let styles = [
        Style::default(),
        Style { width: 30, commas_first: true, operators_last: true, starts_below: true, ..Style::default() },
        Style { width: 50, lists: Lines::Always, types: Letters::Upper, functions: Letters::Upper, ..Style::default() },
    ];
    let mut styles = styles.iter().cycle();
    let mut check = |text: &str, dialect: Dialect| {
        let style = *styles.next().unwrap();
        let run = |text: &str| match format(text, 0..0, dialect, style) {
            Some(edit) => format!("{}{}{}", &text[..edit.range.start], edit.text, &text[edit.range.end..]),
            None => text.to_owned(),
        };
        let new = run(text);
        assert_eq!(read(&new, dialect), read(text, dialect), "{text}\n\nbecame\n\n{new}");
        assert_eq!(run(&new), new, "the second time, from\n\n{text}");
        new != text
    };
    for (dialect, sql) in MANY_STATEMENTS {
        // It would also change nothing if it did nothing.
        assert!((0..3).all(|_| check(sql, *dialect)), "{sql}");
        // With a comment or a line break at each place in turn, and cut off there.
        for (at, _) in sql.match_indices(' ') {
            for gap in ["\n", " /* c */ ", " -- c\n", "\n\n-- c\n"] {
                check(&format!("{}{gap}{}", &sql[..at], &sql[at + 1..]), *dialect);
            }
            check(&sql[..at], *dialect);
        }
    }
}

#[test]
fn formatting_keeps_the_end_of_a_statement_that_is_half_typed() {
    let sql = "select id -- the key\n, ; select 1";
    assert_eq!(formatted(sql, Dialect::Postgres), "select id -- the key\n, ; SELECT 1");
}

#[test]
fn formatting_puts_blank_lines_between_statements_without_an_end() {
    let style = Style { blank_lines: Some(1), ..Style::default() };
    let edit = format("select 1 as a select 2 as b", 0..0, Dialect::TSql, style).unwrap();
    assert_eq!(edit.text, "SELECT 1 AS a\n\nSELECT 2 AS b");
}

/// The text after a change, with `[` and `]` around everything that is selected.
#[track_caller]
fn changed(marked: &str, change: impl Fn(&str, &[std::ops::Range<usize>]) -> Option<LineChange>) -> String {
    let (mut text, mut selections, mut start) = (String::new(), Vec::new(), 0);
    for letter in marked.chars() {
        match letter {
            '[' => start = text.len(),
            ']' => selections.push(start..text.len()),
            letter => text.push(letter),
        }
    }
    let (edit, mut selected) = change(&text, &selections).expect("a change");
    assert_eq!(selected.len(), selections.len());
    let mut text = format!("{}{}{}", &text[..edit.range.start], edit.text, &text[edit.range.end..]);
    // The editor makes one caret of those at the same place.
    selected.sort_by_key(|range| std::cmp::Reverse(range.start));
    selected.dedup();
    for range in selected {
        text.insert(range.end, ']');
        text.insert(range.start, '[');
    }
    text
}

#[test]
fn edits_lines() {
    let copied = |text: &str| changed(text, duplicate);
    assert_eq!(copied("a\nb[]c\nd"), "a\nbc\nb[]c\nd");
    assert_eq!(copied("a [b ]c"), "a b [b ]c");
    let deleted = |text: &str| changed(text, delete_lines);
    assert_eq!(deleted("abc\nde[]f\nghi"), "abc\ngh[]i");
    assert_eq!(deleted("abc\n가나[]다"), "ab[]c");
    assert_eq!(deleted("a[bc\nd]ef"), "[]");
    let moved = |text: &str, down| changed(text, move |text, selection| move_lines(text, selection, down));
    assert_eq!(moved("a\n[b\nc]\nd", true), "a\nd\n[b\nc]");
    assert_eq!(moved("a\nb\n[]c", false), "a\n[]c\nb");
    let joined = |text: &str| changed(text, |text, selection| join_lines(text, selection, Dialect::Postgres));
    assert_eq!(joined("SELECT a[]\n    FROM t\nWHERE x"), "SELECT a[] FROM t\nWHERE x");
    assert_eq!(joined("[f(\n  a,\n  b -- why\n)]"), "f(a,[] b -- why\n)");
    let batches = |text: &str| changed(text, |text, selection| join_lines(text, selection, Dialect::TSql));
    assert_eq!(batches("[SELECT 1,\n  2\nGO\nSELECT 3]"), "SELECT 1,[] 2\nGO\nSELECT 3");
    let cased = |text: &str| changed(text, toggle_case);
    assert_eq!((cased("a fr[]om b"), cased("a [FROM B]")), ("a FR[]OM b".into(), "a [from b]".into()));
    assert_eq!(changed("SELECT\n  [b,\n  C,\n  a]\nFROM t", sort_lines), "SELECT\n[  a,\n  b,\n  C]\nFROM t");
    assert_eq!(changed("[1;\n2;\n3;]", reverse_lines), "[3;\n2;\n1;]");
    assert_eq!(changed("[b,\r\na]\r\n", sort_lines), "[a,\r\nb]\r\n");
}

#[test]
fn edits_lines_at_several_carets() {
    let copied = |text: &str| changed(text, duplicate);
    assert_eq!(copied("a[]\nb\n[]c"), "a\na[]\nb\nc\n[]c");
    assert_eq!(copied("[a] b[] c[]"), "a[a] b c\na b[] c[]");
    assert_eq!(copied("a[] [b]"), "a b[b]\na[] b");
    let deleted = |text: &str| changed(text, delete_lines);
    assert_eq!(deleted("ab[]c\ndef\ng[]hi\n[]jkl\nmno"), "de[]f\nm[]no");
    assert_eq!(deleted("[]a\nb\n[]c"), "[]b");
    let moved = |text: &str, down| changed(text, move |text, selections| move_lines(text, selections, down));
    assert_eq!(moved("a[]\nb[]\nc\n[d]\ne", true), "c\na[]\nb[]\ne\n[d]");
    assert_eq!(moved("a[]\nb\nc[]", false), "a[]\nc[]\nb");
    let joined = |text: &str| changed(text, |text, selections| join_lines(text, selections, Dialect::Postgres));
    assert_eq!(joined("a[]\nb[]\nc\nd[]\ne\nf"), "a b[] c\nd[] e\nf");
    let cased = |text: &str| changed(text, toggle_case);
    assert_eq!(cased("a[]b, [CD], E[]F[]"), "A[]B, [CD], E[]F[]");
    assert_eq!(changed("[b\na]\n--\nx[]\n--\n[2\n1]", sort_lines), "[a\nb]\n--\nx[]\n--\n[1\n2]");
    let commented = |text: &str| changed(text, |text, selections| toggle_comment(text, selections, Dialect::Sqlite));
    assert_eq!(commented("a[]\nb\n-- c[]\nd"), "-- a\n[]b\n-- -- c\n[]d");
    assert_eq!(commented("-- a[]\nx\n  -- [b\n-- c]"), "a\n[]x\n[  b\nc]");
    let block = |text: &str| changed(text, |text, selections| toggle_block_comment(text, selections, Dialect::Sqlite));
    assert_eq!(block("[a], b, [c]"), "/* [a] */, b, /* [c] */");
    assert_eq!(block("/* a[] b[] */, c"), "a[] b[], c");
}

#[test]
fn comments_a_part_out_and_in_again() {
    let toggled = |text: &str| changed(text, |text, selection| toggle_block_comment(text, selection, Dialect::Sqlite));
    assert_eq!(toggled("SELECT a[, b\n, c] FROM t"), "SELECT a/* [, b\n, c] */ FROM t");
    assert_eq!(toggled("SELECT a/* , [b]\n, c */ FROM t"), "SELECT a, [b]\n, c FROM t");
    let nested = |text: &str| changed(text, |text, selection| toggle_block_comment(text, selection, Dialect::Postgres));
    assert_eq!(nested("SELECT a[, b /* c */], '/*'"), "SELECT a/* [, b /* c */] */, '/*'");
}

#[test]
fn finds_the_edit_between_two_texts() {
    let edit = |old: &str, new: &str| Edit::between(old, new).map(|edit| (edit.range, edit.text));
    assert_eq!(edit("SELECT a", "SELECT a"), None);
    assert_eq!(edit("SELECT a FROM t", "SELECT a, b FROM t"), Some((8..8, ", b".into())));
    assert_eq!(edit("aaa", "aa"), Some((2..3, String::new())));
    // These letters differ only in their last byte, and those only in their first one.
    assert_eq!(edit("'가'", "'각'"), Some((1..4, "각".into())));
    assert_eq!(edit("'é'", "'ĩ'"), Some((1..3, "ĩ".into())));
    let edit = Edit::between("a b c", "a long c").unwrap();
    assert_eq!([0, 2, 3, 5].map(|at| edit.moved(at)), [0, 2, 6, 8]);
}

#[test]
fn reads_on_after_queries_that_are_nested_very_deep() {
    let nested = |depth: usize| format!("SELECT * FROM {}a{}", "(SELECT * FROM ".repeat(depth), ") b".repeat(depth));
    let queries = |sql: &str| {
        ripgrip_sql::outline::Outline::new(sql, 0..sql.len(), Dialect::Postgres).map(|outline| outline.queries.len())
    };
    assert_eq!(queries(&nested(50)), Some(51));
    assert_eq!(queries(&nested(3_000)), None);
}

#[test]
fn lays_out_queries_of_duckdb() {
    let sql = "from sales s asof left join prices p on s.at >= p.at select s.tags[1:2], {'a': [1,2]} as kept \
               qualify row_number() over (order by s.id) = 1";
    let formatted = format(sql, 0..0, Dialect::DuckDb, Style::default()).unwrap().text;
    assert_eq!(
        formatted,
        "FROM sales s\n    ASOF LEFT JOIN prices p ON s.at >= p.at\nSELECT s.tags[1:2], {'a': [1, 2]} AS kept\n\
         QUALIFY row_number() OVER (ORDER BY s.id) = 1"
    );
    let shapes = format("select id, fill from shapes", 0..0, Dialect::DuckDb, Style::default()).unwrap().text;
    assert_eq!(shapes, "SELECT id, fill\nFROM shapes");
}

#[test]
fn lays_out_statements_of_clickhouse() {
    let layout = |sql| format(sql, 0..0, Dialect::ClickHouse, Style::default()).unwrap().text;
    assert_eq!(
        layout(
            "with 5 as most select * except (id), any(name) as first, arrayMap(x -> x + 1, sizes) as sizes \
             from events as e final prewhere id > most array join tags as tag where tag != 'it\\'s' \
             group by id with totals order by id with fill from 1 to 9 step 2 limit 1 by id \
             settings max_threads = 1 format JSON"
        ),
        "WITH 5 AS most\nSELECT * EXCEPT (id), any(name) AS first, arrayMap(x -> x + 1, sizes) AS sizes\n\
         FROM events AS e FINAL\nPREWHERE id > most\n    ARRAY JOIN tags AS tag\nWHERE tag != 'it\\'s'\n\
         GROUP BY id WITH TOTALS\nORDER BY id WITH FILL FROM 1 TO 9 STEP 2\nLIMIT 1 BY id\n\
         SETTINGS max_threads = 1\nFORMAT JSON"
    );
    assert_eq!(
        layout(
            "create table events (id UInt64, type String default '', index i type type minmax granularity 4) \
             engine = MergeTree partition by toYYYYMM(at) order by (id, type) settings index_granularity = 1"
        ),
        "CREATE TABLE events (\n    id UInt64,\n    type String DEFAULT '',\n    \
         INDEX i type TYPE minmax GRANULARITY 4\n) ENGINE = MergeTree\nPARTITION BY toYYYYMM(at)\n\
         ORDER BY (id, type)\nSETTINGS index_granularity = 1"
    );
}

/// In these, a colon stands between two values, and is no sign of a parameter.
#[test]
fn finds_parameters_next_to_the_colons_of_duckdb_and_clickhouse() {
    let styles = ParameterStyles::new("${name}");
    let names = |sql, dialect| parameters(sql, dialect, &styles).into_iter().map(|p| p.name).collect::<Vec<_>>();
    let sql = "SELECT tags[1:${last}], {'a': ${first}} FROM sales";
    assert_eq!(names(sql, Dialect::DuckDb), ["${last}", "${first}"]);
    let sql = "SELECT id > 1 ? ${yes} : ${no}, map('a', 1) FROM events";
    assert_eq!(names(sql, Dialect::ClickHouse), ["${yes}", "${no}"]);
}

#[test]
fn finds_where_the_statements_of_oracle_end() {
    let found =
        |text: &str| -> Vec<String> { statements(text, Dialect::Oracle).into_iter().map(str::to_owned).collect() };
    assert_eq!(found("SELECT 1 FROM dual;\nSELECT 2 FROM dual"), ["SELECT 1 FROM dual", "SELECT 2 FROM dual"]);
    assert_eq!(found("SELECT 8\n/ 2 FROM dual\n/\nSELECT 1"), ["SELECT 8\n/ 2 FROM dual", "SELECT 1"]);
    let block = "DECLARE\n  n NUMBER := 1;\nBEGIN\n  IF n = 1 THEN\n    n := CASE n WHEN 1 THEN 2 END;\n  END IF;\n  \
                 FOR i IN 1..3 LOOP NULL; END LOOP;\nEXCEPTION WHEN OTHERS THEN NULL;\nEND;";
    assert_eq!(found(&format!("{block}\n/\nCOMMIT;")), [block, "COMMIT"]);
    assert_eq!(found(&format!("{block}\nCOMMIT;")), [block, "COMMIT"]);
    let package = "CREATE OR REPLACE PACKAGE BODY shop AS\n  total NUMBER;\n  PROCEDURE fill(n NUMBER) IS\n    \
                   TYPE list IS TABLE OF NUMBER;\n    FUNCTION one RETURN NUMBER IS BEGIN RETURN 1; END;\n  BEGIN\n    \
                   NULL;\n  END fill;\nBEGIN\n  total := 0;\nEND shop;";
    assert_eq!(found(&format!("{package}\nSELECT 1 FROM dual;")), [package, "SELECT 1 FROM dual"]);
    let head = "CREATE PACKAGE shop AS\n  PROCEDURE fill(n NUMBER);\n  total NUMBER;\nEND;";
    assert_eq!(found(&format!("{head}\nCOMMIT;")), [head, "COMMIT"]);
    let trigger = "CREATE TRIGGER t BEFORE INSERT ON a FOR EACH ROW\nDECLARE x NUMBER;\nBEGIN\n  :new.id := 1;\nEND;";
    assert_eq!(found(&format!("{trigger}\nCOMMIT;")), [trigger, "COMMIT"]);
    assert_eq!(
        found("CREATE TYPE pair AS OBJECT (a NUMBER, b DATE);\nCREATE TABLE begin_end (id NUMBER);"),
        ["CREATE TYPE pair AS OBJECT (a NUMBER, b DATE);", "CREATE TABLE begin_end (id NUMBER)"]
    );
    assert_eq!(
        found("SET SERVEROUTPUT ON\nPROMPT it's ready;\nSELECT q'[it's; here]' FROM dual;\nSET TRANSACTION READ ONLY;"),
        ["SELECT q'[it's; here]' FROM dual", "SET TRANSACTION READ ONLY"]
    );
}

#[test]
fn knows_the_queries_of_oracle() {
    let sql = "SELECT e.name FROM staff e START WITH e.boss IS NULL CONNECT BY PRIOR e.id = e.boss MINUS SELECT name \
               FROM old";
    assert!(single_table(sql, Dialect::Oracle).is_none());
    let tree = sql.split(" MINUS").next().unwrap();
    assert_eq!(single_table(tree, Dialect::Oracle).unwrap().name, "STAFF");
    assert_eq!(ripgrip_sql::name_of("orders", Dialect::Oracle), "ORDERS");
    assert_eq!(ripgrip_sql::name_of("\"Orders\"", Dialect::Oracle), "Orders");
    let quoted = |name| ripgrip_sql::needs_quotes(name, Dialect::Oracle);
    assert_eq!(["ORDERS", "SERIAL#", "orders", "DATE", "1A"].map(quoted), [false, false, true, true, true]);
}
