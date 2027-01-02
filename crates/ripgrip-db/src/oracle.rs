//! What the system views of Oracle tell about its schemas.
//!
//! A schema there is the same as a user. The views named `ALL_…` only have what the login may see.

use std::collections::BTreeMap;

use crate::{
    ColumnInfo, Engine, Value,
    catalog::{CatalogQueries, Row, Scope, flag, optional, text},
    complete::identifier,
    edit::literal,
    words::Words,
};

const ENGINE: Engine = Engine::Oracle;

/// The usual formats show neither the century nor the time, and depend on the country. With these, the server also reads
/// what the app writes.
pub(crate) const FORMATS: &str = "ALTER SESSION SET NLS_DATE_FORMAT = 'YYYY-MM-DD HH24:MI:SS' \
    NLS_TIMESTAMP_FORMAT = 'YYYY-MM-DD HH24:MI:SS.FF' \
    NLS_TIMESTAMP_TZ_FORMAT = 'YYYY-MM-DD HH24:MI:SS.FF TZR TZD' \
    NLS_NUMERIC_CHARACTERS = '.,'";

/// Every server has dozens of users of its own.
const OWN: &str = "(SELECT username FROM all_users WHERE oracle_maintained = 'N')";

/// The names of what belongs to a materialized view and is not one of the tables of the user.
const OF_SNAPSHOTS: &str = "^(MLOG|RUPD)\\$_";

/// The columns that stand for an expression, or for one that is sorted downwards.
const HIDDEN_COLUMN: &str = "'SYS\\_NC%$' ESCAPE '\\'";

/// Whether the server has made a column of this name for itself.
pub(crate) fn is_hidden(column: &str) -> bool {
    column.starts_with("SYS_NC") && column.ends_with('$')
}

pub(crate) fn own(name: &str) -> String {
    format!("{name} IN {OWN}")
}

/// The users that the server makes by itself, as far as they own something that can be seen.
pub(crate) fn is_of_server(schema: &str) -> bool {
    const USERS: [&str; 30] = [
        "ANONYMOUS",
        "APPQOSSYS",
        "AUDSYS",
        "CTXSYS",
        "DBSFWUSER",
        "DBSNMP",
        "DVF",
        "DVSYS",
        "EXFSYS",
        "FLOWS_FILES",
        "GGSYS",
        "GSMADMIN_INTERNAL",
        "GSMCATUSER",
        "GSMUSER",
        "LBACSYS",
        "MDDATA",
        "MDSYS",
        "OJVMSYS",
        "OLAPSYS",
        "ORACLE_OCM",
        "ORDDATA",
        "ORDSYS",
        "OUTLN",
        "PUBLIC",
        "SYS",
        "SYSTEM",
        "VECSYS",
        "WMSYS",
        "XDB",
        "XS$NULL",
    ];
    USERS.contains(&schema) || schema.starts_with("APEX_")
}

pub(crate) fn text_of(text: &str) -> String {
    literal(ENGINE, &Value::Text(text.to_owned()))
}

/// A name from a system view as SQL, with quotes if it needs them.
pub(crate) fn name_sql(name: &str) -> String {
    format!("CASE WHEN REGEXP_LIKE({name}, '^[A-Z][A-Z0-9_$#]*$') THEN {name} ELSE '\"' || {name} || '\"' END")
}

/// The type of a column `c` of `ALL_TAB_COLS`.
///
/// `VARCHAR2(20)` is as many bytes or letters as the session says. It is bytes almost everywhere.
pub(crate) fn type_sql() -> String {
    format!(
        "CASE
             WHEN c.data_type_owner NOT IN ('SYS', 'PUBLIC')
                 THEN CASE WHEN c.data_type_owner <> SYS_CONTEXT('USERENV', 'CURRENT_SCHEMA')
                           THEN {owner} || '.' END || {name}
             WHEN c.data_type IN ('VARCHAR2', 'CHAR')
                 THEN c.data_type || '(' || CASE c.char_used WHEN 'C' THEN c.char_length || ' CHAR'
                      ELSE c.data_length || (SELECT CASE p.value WHEN 'CHAR' THEN ' BYTE' END
                                             FROM nls_session_parameters p
                                             WHERE p.parameter = 'NLS_LENGTH_SEMANTICS') END || ')'
             WHEN c.data_type IN ('NVARCHAR2', 'NCHAR') THEN c.data_type || '(' || c.char_length || ')'
             WHEN c.data_type IN ('RAW', 'UROWID') THEN c.data_type || '(' || c.data_length || ')'
             WHEN c.data_type = 'FLOAT' THEN 'FLOAT(' || c.data_precision || ')'
             WHEN c.data_type = 'NUMBER' AND COALESCE(c.data_precision, c.data_scale) IS NOT NULL
                 THEN 'NUMBER(' || COALESCE(TO_CHAR(c.data_precision), '*')
                      || CASE WHEN c.data_precision IS NULL OR c.data_scale <> 0 THEN ',' || c.data_scale END || ')'
             ELSE c.data_type END",
        owner = name_sql("c.data_type_owner"),
        name = name_sql("c.data_type")
    )
}

/// The constraints `k` of these types with their columns `x`. A nested table has one that nobody has made.
pub(crate) fn keys(types: &str) -> String {
    format!(
        "all_constraints k
         JOIN all_cons_columns x ON x.owner = k.owner AND x.constraint_name = k.constraint_name
             AND x.table_name = k.table_name
         WHERE k.constraint_type IN ({types}) AND k.table_name NOT LIKE 'BIN$%' AND x.column_name NOT LIKE {HIDDEN_COLUMN}
             AND NOT EXISTS (SELECT 1 FROM all_nested_tables n
                             WHERE n.owner = k.owner AND n.parent_table_name = k.table_name
                                 AND n.parent_table_column = x.column_name)"
    )
}

/// The indexes `i` that somebody has made. Some are there for a constraint, see [`OF_CONSTRAINTS`].
pub(crate) const INDEXES: &str = "\
i.index_type <> 'LOB' AND i.index_name NOT LIKE 'I\\_SNAP$\\_%' ESCAPE '\\' AND i.index_name NOT LIKE 'SYS\\_%' ESCAPE '\\'
AND i.table_name NOT LIKE 'BIN$%'";

/// Joins an index `i` with the constraint `k` that it is there for. With a `NOT EXISTS`, the server looks at the
/// constraints once for each index, and takes half a minute for 2,500 tables.
pub(crate) const OF_CONSTRAINTS: &str = "\
LEFT JOIN (SELECT DISTINCT owner, table_name, index_name FROM all_constraints
           WHERE constraint_type IN ('P', 'U') AND index_name IS NOT NULL) k
    ON k.owner = i.table_owner AND k.table_name = i.table_name AND k.index_name = i.index_name";

/// Lists and XML are in hidden columns, and the one that shows them counts as virtual, too. But it has no expression.
pub(crate) const IS_COMPUTED: &str = "\
CASE WHEN c.virtual_column = 'YES' AND c.default_length > 0 THEN 1 ELSE 0 END";

/// The tables `t` of a user, and the materialized views `m` with their rows.
pub(crate) const TABLES: &str = "\
all_all_tables t
LEFT JOIN all_mviews m ON m.owner = t.owner AND m.container_name = t.table_name
WHERE t.dropped = 'NO' AND t.nested = 'NO' AND t.secondary = 'N' AND COALESCE(t.iot_type, 'IOT') = 'IOT'";

pub(crate) fn catalog(scope: &Scope<'_>) -> CatalogQueries {
    let of_table = |schema: &str, table: &str| scope.of_tables(&scope.is_loaded(schema), table);
    // Many logins only use what belongs to another user, and have nothing themselves.
    let own = format!(
        "({} AND (u.username = SYS_CONTEXT('USERENV', 'CURRENT_SCHEMA')
                  OR u.username IN (SELECT o.owner FROM all_objects o)))",
        own("u.username")
    );
    CatalogQueries {
        schemas: scope.schemas(&own, "u.username", "all_users u"),
        default_schema: "SELECT SYS_CONTEXT('USERENV', 'CURRENT_SCHEMA') FROM dual".into(),
        tables: format!(
            "SELECT t.owner, t.table_name, CASE WHEN m.mview_name IS NULL THEN 'table' ELSE 'matview' END,
                    CASE WHEN m.mview_name IS NULL THEN c.comments
                         ELSE (SELECT s.comments FROM all_mview_comments s
                               WHERE s.owner = m.owner AND s.mview_name = m.mview_name
                                 AND s.comments NOT LIKE 'snapshot table for snapshot %') END
             FROM {} AND NOT REGEXP_LIKE(t.table_name, '{OF_SNAPSHOTS}') AND {}
             UNION ALL
             SELECT v.owner, v.view_name, 'view', c.comments
             FROM all_views v LEFT JOIN all_tab_comments c ON c.owner = v.owner AND c.table_name = v.view_name
             WHERE {}
             ORDER BY 1, 2",
            TABLES.replacen(
                "WHERE",
                "LEFT JOIN all_tab_comments c ON c.owner = t.owner AND c.table_name = t.table_name\nWHERE",
                1
            ),
            of_table("t.owner", "t.table_name"),
            of_table("v.owner", "v.view_name")
        ),
        // `*` does not have the invisible columns either. The last one goes to [`complete_columns`].
        columns: format!(
            "SELECT c.owner, c.table_name, c.column_name, {}, CASE c.nullable WHEN 'N' THEN 1 ELSE 0 END,
                    CASE WHEN p.column_name IS NULL THEN 0 ELSE 1 END,
                    {IS_COMPUTED}, c.data_default, d.comments,
                    CASE c.identity_column WHEN 'YES' THEN 1 ELSE 0 END, NULL, NULL, 0,
                    CASE c.default_on_null WHEN 'YES' THEN 1 ELSE 0 END
             FROM all_tab_cols c
             LEFT JOIN (SELECT k.owner, k.table_name, x.column_name FROM {} AND k.status = 'ENABLED') p
                 ON p.owner = c.owner AND p.table_name = c.table_name AND p.column_name = c.column_name
             LEFT JOIN all_col_comments d
                 ON d.owner = c.owner AND d.table_name = c.table_name AND d.column_name = c.column_name
             WHERE c.hidden_column = 'NO' AND {}
             ORDER BY c.owner, c.table_name, c.column_id",
            type_sql(),
            keys("'P'"),
            of_table("c.owner", "c.table_name")
        ),
        indexes: format!(
            "SELECT k.owner, k.table_name, k.constraint_name, 1, x.column_name, 1, 0, x.position
             FROM {} AND k.status = 'ENABLED' AND {}
             UNION ALL
             SELECT i.table_owner, i.table_name, i.index_name, CASE i.uniqueness WHEN 'UNIQUE' THEN 1 ELSE 0 END,
                    CASE WHEN x.column_name NOT LIKE {HIDDEN_COLUMN} THEN x.column_name END, 0, 0, x.column_position
             FROM all_indexes i
             JOIN all_ind_columns x ON x.index_owner = i.owner AND x.index_name = i.index_name
             {OF_CONSTRAINTS}
             WHERE {INDEXES} AND k.index_name IS NULL AND {}
             ORDER BY 1, 2, 6 DESC, 3, 8",
            keys("'P', 'U'"),
            of_table("k.owner", "k.table_name"),
            of_table("i.table_owner", "i.table_name")
        ),
        foreign_keys: format!(
            "SELECT k.owner, k.table_name, k.constraint_name, x.column_name, r.owner, r.table_name, y.column_name
             FROM all_constraints k
             JOIN all_constraints r ON r.owner = k.r_owner AND r.constraint_name = k.r_constraint_name
             JOIN all_cons_columns x ON x.owner = k.owner AND x.constraint_name = k.constraint_name
             JOIN all_cons_columns y ON y.owner = r.owner AND y.constraint_name = r.constraint_name
                 AND y.position = x.position
             WHERE k.constraint_type = 'R' AND k.table_name NOT LIKE 'BIN$%' AND {}
             ORDER BY 1, 2, 3, x.position",
            of_table("k.owner", "k.table_name")
        ),
        // One row for each argument, which [`routines`] puts together. A list of many is too long for a text there.
        routines: Some(format!(
            "SELECT o.owner, o.object_name, a.argument_name,
                    CASE a.in_out WHEN 'IN' THEN NULL WHEN 'IN/OUT' THEN 'IN OUT' ELSE a.in_out END,
                    COALESCE(CASE WHEN a.type_name IS NULL THEN NULL
                                  WHEN a.type_owner IN ('SYS', 'PUBLIC', o.owner) THEN a.type_name
                                  ELSE a.type_owner || '.' || a.type_name END
                             || CASE WHEN a.type_subname IS NOT NULL THEN '.' || a.type_subname END,
                             a.pls_type, a.data_type),
                    CASE o.object_type WHEN 'PROCEDURE' THEN 1 ELSE 0 END,
                    CASE p.pipelined WHEN 'YES' THEN 1 ELSE 0 END
             FROM all_objects o
             LEFT JOIN all_arguments a
                 ON a.object_id = o.object_id AND a.package_name IS NULL AND a.data_level = 0 AND a.position > 0
             LEFT JOIN all_procedures p ON p.object_id = o.object_id AND p.subprogram_id = 1
             WHERE o.object_type IN ('FUNCTION', 'PROCEDURE') AND {}
             ORDER BY o.owner, o.object_name, a.position",
            scope.is_loaded("o.owner")
        )),
        databases: None,
    }
}

/// Puts the default into the form that a definition has behind `DEFAULT`.
pub(crate) fn complete_columns(rows: &mut [Row]) {
    const DEFAULT: usize = 7;
    for row in rows {
        // That of a numbered column is its hidden sequence.
        let default = optional(row, DEFAULT).filter(|_| !flag(row, 9));
        let default = default.map(|sql| sql.trim().to_owned()).filter(|sql| !sql.is_empty());
        let on_null = if flag(row, 13) { "ON NULL " } else { "" };
        row[DEFAULT] = default.map_or(Value::Null, |sql| Value::Text(format!("{on_null}{sql}")));
    }
}

/// From one row for each argument to one row for each routine.
pub(crate) fn routines(rows: &[Row]) -> Vec<Row> {
    let mut routines: BTreeMap<(String, String), (Vec<String>, Value, Value)> = BTreeMap::new();
    for row in rows {
        let (arguments, ..) = routines
            .entry((text(row, 0), text(row, 1)))
            .or_insert_with(|| (Vec::new(), row[5].clone(), row[6].clone()));
        if let Some(name) = optional(row, 2) {
            let words = [Some(identifier(ENGINE, &name)), optional(row, 3), optional(row, 4)];
            arguments.push(words.into_iter().flatten().collect::<Vec<_>>().join(" "));
        }
    }
    let routine = |((schema, name), (arguments, is_procedure, is_table)): ((String, String), (Vec<String>, _, _))| {
        let [schema, name, arguments] = [schema, name, arguments.join(", ")].map(Value::Text);
        vec![schema, name, arguments, is_procedure, is_table]
    };
    routines.into_iter().map(routine).collect()
}

/// What the explorer shows besides tables and routines. See [`crate::others::queries`].
pub(crate) fn others(scope: &Scope<'_>) -> Vec<String> {
    let of_table = |schema: &str, table: &str| scope.of_tables(&scope.is_loaded(schema), table);
    vec![
        format!(
            "SELECT k.owner, 'CONSTRAINT', k.constraint_name, k.table_name,
                    'CHECK (' || SUBSTR(k.search_condition_vc, 1, 1000) || ')',
                    CASE k.status WHEN 'DISABLED' THEN 1 ELSE 0 END
             FROM all_constraints k WHERE {CHECKS} AND {}",
            of_table("k.owner", "k.table_name")
        ),
        format!(
            "SELECT t.owner, 'TRIGGER', t.trigger_name, t.table_name,
                    REGEXP_REPLACE(t.trigger_type, ' (EACH ROW|STATEMENT)$') || ' ' || TRIM(t.triggering_event),
                    CASE t.status WHEN 'DISABLED' THEN 1 ELSE 0 END
             FROM all_triggers t
             WHERE t.table_owner = t.owner AND t.base_object_type IN ('TABLE', 'VIEW')
                 AND t.trigger_name NOT LIKE 'BIN$%' AND {}",
            of_table("t.owner", "t.table_name")
        ),
        format!(
            "SELECT s.sequence_owner, 'SEQUENCE', s.sequence_name, NULL, NULL, 0
             FROM all_sequences s WHERE {SEQUENCES} AND {}",
            scope.is_loaded("s.sequence_owner")
        ),
        format!(
            "SELECT t.owner, 'TYPE', t.type_name, NULL,
                    CASE c.coll_type WHEN 'VARYING ARRAY' THEN 'VARRAY OF ' WHEN 'TABLE' THEN 'TABLE OF '
                                     ELSE t.typecode END || c.elem_type_name, 0
             FROM all_types t LEFT JOIN all_coll_types c ON c.owner = t.owner AND c.type_name = t.type_name
             WHERE {TYPES} AND {}",
            scope.is_loaded("t.owner")
        ),
        format!(
            "SELECT s.owner, 'SYNONYM', s.synonym_name, NULL,
                    'FOR ' || CASE WHEN s.table_owner IS NOT NULL THEN s.table_owner || '.' END || s.table_name
                    || CASE WHEN s.db_link IS NOT NULL THEN '@' || s.db_link END, 0
             FROM all_synonyms s WHERE s.owner <> 'PUBLIC' AND {}",
            scope.is_loaded("s.owner")
        ),
        format!(
            "SELECT o.owner, 'PACKAGE', o.object_name, NULL, NULL, 0
             FROM all_objects o WHERE o.object_type = 'PACKAGE' AND {}",
            scope.is_loaded("o.owner")
        ),
    ]
}

/// The constraints `k` with a condition, without those that only say `NOT NULL`. A long condition is not in there.
pub(crate) const CHECKS: &str = "\
k.constraint_type = 'C' AND k.table_name NOT LIKE 'BIN$%'
AND (k.search_condition_vc IS NULL OR NOT REGEXP_LIKE(k.search_condition_vc, '^\"[^\"]+\" IS NOT NULL$'))";

/// The sequences `s` that do not belong to a numbered column.
pub(crate) const SEQUENCES: &str = "s.sequence_name NOT LIKE 'ISEQ$$\\_%' ESCAPE '\\'";

/// The types `t` that somebody has made. A package makes some for itself.
pub(crate) const TYPES: &str = "\
t.type_name NOT LIKE 'SYS\\_PLSQL\\_%' ESCAPE '\\' AND t.type_name NOT LIKE 'SYSTP%' AND t.type_name NOT LIKE 'BIN$%'";

/// What a column has behind its type in a definition.
pub(crate) fn rules(info: &ColumnInfo) -> String {
    let mut sql = String::new();
    if info.identity {
        sql += " GENERATED BY DEFAULT ON NULL AS IDENTITY";
    } else if let Some(default) = &info.default {
        sql += &format!(" DEFAULT {default}");
    }
    // A primary key and a numbered column say this already.
    if info.not_null && !info.primary_key && !info.identity {
        sql += " NOT NULL";
    }
    sql
}

/// Lets a numbered column go on behind the largest number that it has. `how` is a part of its definition, such as
/// `BY DEFAULT ON NULL`.
pub(crate) fn go_on_numbering(table: &str, column: &str, how: &str) -> String {
    format!("ALTER TABLE {table} MODIFY {column} GENERATED {how} AS IDENTITY (START WITH LIMIT VALUE)")
}

/// Calls a procedure, with a parameter for each value that it takes. What it gives back needs a variable.
pub(crate) fn call(routine: &str, arguments: &str) -> String {
    let (mut variables, mut values, mut shown) = (String::new(), Vec::new(), String::new());
    for argument in crate::template::split_list(arguments) {
        let quoted = argument.strip_prefix('"').and_then(|rest| rest.find('"')).map(|end| end + 2);
        let (name, rest) = argument.split_at(quoted.or_else(|| argument.find(' ')).unwrap_or(argument.len()));
        let rest = rest.trim_start();
        let modes = ["IN OUT ", "OUT "].into_iter();
        let (mode, type_name) =
            modes.filter_map(|mode| Some((mode, rest.strip_prefix(mode)?))).next().unwrap_or(("", rest));
        // It cannot be a parameter of the app otherwise.
        let parameter: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
        if mode.is_empty() {
            values.push(format!(":{parameter}"));
            continue;
        }
        let length = match type_name {
            "VARCHAR2" => "(32767)",
            "CHAR" | "NCHAR" | "NVARCHAR2" | "RAW" => "(2000)",
            _ => "",
        };
        let start = if mode == "OUT " { String::new() } else { format!(" := :{parameter}") };
        variables += &format!("  {name} {type_name}{length}{start};\n");
        values.push(name.to_owned());
        let has_text =
            ["BINARY_DOUBLE", "BINARY_FLOAT", "CHAR", "CLOB", "DATE", "FLOAT", "NCHAR", "NUMBER", "NVARCHAR2"];
        if has_text.contains(&type_name)
            || ["VARCHAR2", "RAW", "TIMESTAMP", "INTERVAL"].iter().any(|t| type_name.starts_with(t))
        {
            let label = text_of(&format!("{} = ", name.trim_matches('"')));
            shown += &format!("  DBMS_OUTPUT.PUT_LINE({label} || {name});\n");
        }
    }
    let declared = if variables.is_empty() { String::new() } else { format!("DECLARE\n{variables}") };
    let values = if values.is_empty() { String::new() } else { format!("({})", values.join(", ")) };
    format!("{declared}BEGIN\n  {routine}{values};\n{shown}END;\n")
}

/// What differs, as parts of an `ALTER TABLE`. What is not in there stays as it is.
pub(crate) fn changes(before: &ColumnInfo, info: &ColumnInfo) -> Vec<String> {
    let name = identifier(ENGINE, &info.name);
    let mut clauses = Vec::new();
    if before.identity && !info.identity {
        clauses.push(format!("MODIFY {name} DROP IDENTITY"));
    }
    let mut change = String::new();
    if before.type_name != info.type_name {
        change += &format!(" {}", info.type_name);
    }
    if before.default != info.default && !info.identity {
        change += &format!(" DEFAULT {}", info.default.as_deref().unwrap_or("NULL"));
    }
    if before.not_null != info.not_null && !info.primary_key && !info.identity {
        change += if info.not_null { " NOT NULL" } else { " NULL" };
    }
    if !change.is_empty() {
        clauses.push(format!("MODIFY {name}{change}"));
    }
    clauses
}

// ----------------------------------------------------------------------------
// Values
// ----------------------------------------------------------------------------

/// The longest text in a statement has this many bytes.
const LONGEST_TEXT: usize = 4_000;

/// What no literal can say, such as `inf`. Only two types have such numbers.
pub(crate) fn odd_number(number: &str) -> String {
    match number.to_ascii_lowercase().trim_start_matches('+') {
        "nan" => "BINARY_DOUBLE_NAN".into(),
        "inf" | "infinity" => "BINARY_DOUBLE_INFINITY".into(),
        "-inf" | "-infinity" => "-BINARY_DOUBLE_INFINITY".into(),
        _ => text_literal(number),
    }
}

/// A text as SQL. What is too long for a literal is put together from several.
pub(crate) fn text_literal(text: &str) -> String {
    let quoted = |text: &str| format!("'{}'", text.replace('\'', "''"));
    if text.len() <= LONGEST_TEXT {
        return quoted(text);
    }
    let (mut pieces, mut left) = (Vec::new(), text);
    while !left.is_empty() {
        let end = (0..=left.len().min(LONGEST_TEXT)).rev().find(|end| left.is_char_boundary(*end)).unwrap_or_default();
        let (piece, rest) = left.split_at(end);
        pieces.push(format!("TO_CLOB({})", quoted(piece)));
        left = rest;
    }
    // SQL*Plus takes no longer lines.
    pieces.join("\n|| ")
}

/// Without the length and so on.
pub(crate) fn base(type_name: &str) -> &str {
    type_name.split('(').next().unwrap_or_default().trim_end()
}

/// Whether only a `BINARY_DOUBLE` has such a number. As a `NUMBER`, it would be an error or 0.
pub(crate) fn is_beyond_numbers(text: &str) -> bool {
    let size = text.parse::<f64>().unwrap_or_default().abs();
    size.is_finite() && size != 0. && !(1e-130..1e126).contains(&size)
}

/// A literal for a column of this type, if it differs from the one for a text or a number. It does not depend on how the
/// session writes its times.
pub(crate) fn typed_literal(type_name: &str, value: &Value) -> Option<String> {
    match (base(type_name), value) {
        // As a number of the other kind, it could be too large.
        ("BINARY_DOUBLE", Value::Number(number)) if crate::value::is_plain_number(number) => Some(format!("{number}d")),
        ("BINARY_FLOAT", Value::Number(number)) if crate::value::is_plain_number(number) => Some(format!("{number}f")),
        ("DATE", Value::Text(time)) => {
            let format = match time_parts(time)? {
                (false, _) => "YYYY-MM-DD",
                (true, "") => "YYYY-MM-DD HH24:MI:SS",
                _ => return None,
            };
            Some(format!("TO_DATE('{time}', '{format}')"))
        }
        ("TIMESTAMP", Value::Text(time)) => {
            let (has_time, rest) = time_parts(time)?;
            let rest =
                rest.strip_prefix('.').map_or(rest, |rest| rest.trim_start_matches(|c: char| c.is_ascii_digit()));
            let is_zone = |letter: char| letter.is_ascii_alphanumeric() || "+-:/_ ".contains(letter);
            (has_time && rest.chars().all(is_zone)).then(|| format!("TIMESTAMP '{time}'"))
        }
        // It does not become one by itself if it is long.
        ("XMLTYPE", Value::Text(text)) if text.len() > LONGEST_TEXT => Some(format!("XMLTYPE({})", text_literal(text))),
        (own, Value::Text(text)) if !can_be_compared(type_name) => made_of_literals(own, text),
        _ => None,
    }
}

/// An object or a list, as the SQL that makes it. The value can come from anywhere, so all else stays a text.
fn made_of_literals(type_name: &str, sql: &str) -> Option<String> {
    use ripgrip_sql::{TokenKind, name_of, tokenize};
    let tokens: Vec<_> = tokenize(sql, ENGINE.dialect()).into_iter().filter(|token| !token.is_trivia()).collect();
    let word = |index: usize| tokens.get(index).map(|token| &sql[token.range()]);
    let own = type_name.rsplit('.').next().unwrap_or_default();
    if name_of(word(0)?, ENGINE.dialect()) != name_of(own, ENGINE.dialect()) || word(1)? != "(" {
        return None;
    }
    let mut depth = 0;
    for (index, token) in tokens.iter().enumerate().skip(1) {
        let is_fine = match (token.kind, word(index)?) {
            (TokenKind::String | TokenKind::Number, _) | (_, "," | "-" | "||") => true,
            (_, "(") => {
                depth += 1;
                matches!(tokens[index - 1].kind, TokenKind::Ident | TokenKind::Keyword | TokenKind::QuotedIdent)
            }
            (_, ")") => {
                depth -= 1;
                depth > 0 || index + 1 == tokens.len()
            }
            (_, "NULL" | "BINARY_DOUBLE_INFINITY" | "BINARY_DOUBLE_NAN") => true,
            _ => word(index + 1) == Some("("),
        };
        if !is_fine {
            return None;
        }
    }
    (depth == 0).then(|| format!("{type_name}{}", &sql[tokens[1].start..]))
}

/// A time of a file, such as `2024-02-03T10:00Z`, as the server reads it for a column of this type. What is no such time
/// stays as it is.
pub(crate) fn time(type_name: &str, text: &str) -> String {
    let base = base(type_name);
    let read = || {
        let has_zone = type_name.contains("TIME ZONE");
        if !matches!(base, "DATE" | "TIMESTAMP") || !text.is_ascii() {
            return None;
        }
        let (day, rest) = text.split_at_checked(10)?;
        time_parts(day)?;
        let Some(rest) = rest.strip_prefix(['T', 't', ' ']) else {
            return rest.is_empty().then(|| if base == "DATE" { day.to_owned() } else { format!("{day} 00:00:00") });
        };
        let end = rest.find(|letter: char| !letter.is_ascii_digit() && letter != ':' && letter != '.');
        let (time, zone) = rest.split_at(end.unwrap_or(rest.len()));
        let (time, fraction) = time.split_once('.').map_or((time, ""), |(time, fraction)| (time, fraction));
        let time = if time.len() == 5 { format!("{time}:00") } else { time.to_owned() };
        time_parts(&format!("{day} {time}"))?;
        // A date has no room for these. The server says so.
        if base == "DATE" && !fraction.trim_end_matches('0').is_empty() {
            return None;
        }
        let fraction = if fraction.is_empty() || base == "DATE" { String::new() } else { format!(".{fraction}") };
        let zone = zone.trim_start();
        let sign = zone.chars().next().filter(|sign| matches!(sign, '+' | '-'));
        let digits: String = zone.chars().filter(char::is_ascii_digit).collect();
        let zone = match (sign, digits.len()) {
            // Without a zone, it is the one of the session.
            _ if zone.is_empty() || !has_zone => String::new(),
            _ if zone.eq_ignore_ascii_case("z") => " +00:00".to_owned(),
            (Some(sign), 2) => format!(" {sign}{digits}:00"),
            (Some(sign), 4) => format!(" {sign}{}:{}", &digits[..2], &digits[2..]),
            _ => format!(" {zone}"),
        };
        Some(format!("{day} {time}{fraction}{zone}"))
    };
    read().unwrap_or_else(|| text.to_owned())
}

/// Whether there is a time behind the day, and what follows its seconds.
fn time_parts(text: &str) -> Option<(bool, &str)> {
    let fits = |text: &str, form: &str| {
        text.len() == form.len()
            && text.bytes().zip(form.bytes()).all(|(a, b)| if b == b'0' { a.is_ascii_digit() } else { a == b })
    };
    let (day, rest) = text.split_at_checked(10).filter(|(day, _)| fits(day, "0000-00-00"))?;
    if rest.is_empty() {
        return Some((false, day));
    }
    let (time, rest) = rest.split_at_checked(9).filter(|(time, _)| fits(time, " 00:00:00"))?;
    debug_assert!(time.starts_with(' '));
    Some((true, rest))
}

/// Whether a condition can name a column of this type at all.
pub(crate) fn can_be_compared(type_name: &str) -> bool {
    let base = base(type_name);
    const PLAIN: [&str; 24] = [
        "BINARY_DOUBLE",
        "BINARY_FLOAT",
        "BLOB",
        "BOOLEAN",
        "CHAR",
        "CLOB",
        "DATE",
        "DOUBLE PRECISION",
        "FLOAT",
        "INTEGER",
        "INTERVAL DAY",
        "INTERVAL YEAR",
        "JSON",
        "NCHAR",
        "NCLOB",
        "NUMBER",
        "NVARCHAR2",
        "RAW",
        "REAL",
        "ROWID",
        "TIMESTAMP",
        "UROWID",
        "VARCHAR2",
        "XMLTYPE",
    ];
    PLAIN.contains(&base)
}

/// A column as the text that its cell shows, more or less.
pub(crate) fn shown_text(name: &str, type_name: &str) -> String {
    match base(type_name) {
        "CHAR" | "CLOB" | "NCHAR" | "NCLOB" | "NVARCHAR2" | "VARCHAR2" => name.to_owned(),
        "JSON" => format!("JSON_SERIALIZE({name} RETURNING CLOB)"),
        "XMLTYPE" => format!("XMLSERIALIZE(CONTENT {name} AS CLOB NO INDENT)"),
        "BOOLEAN" => format!("CASE WHEN {name} THEN 'true' WHEN NOT {name} THEN 'false' END"),
        // It writes .5 for 0.5.
        "BINARY_DOUBLE" | "BINARY_FLOAT" | "FLOAT" | "NUMBER" => {
            format!("REGEXP_REPLACE(TO_CHAR({name}), '^(-?)\\.', '\\10.')")
        }
        _ => format!("TO_CHAR({name})"),
    }
}

/// What stands on both sides of an operator. Long values have no operators of their own.
pub(crate) fn sides(name: &str, type_name: &str, value: &Value) -> (String, String) {
    let sql = || literal(ENGINE, value);
    let compared = |left: String, right: String| (format!("DBMS_LOB.COMPARE({left}, {right})"), "0".to_owned());
    match base(type_name) {
        "CLOB" => compared(name.to_owned(), format!("TO_CLOB({})", sql())),
        "NCLOB" => compared(name.to_owned(), format!("TO_NCLOB({})", sql())),
        "BLOB" => compared(name.to_owned(), format!("TO_BLOB({})", sql())),
        "JSON" => compared(format!("JSON_SERIALIZE({name} RETURNING CLOB)"), format!("TO_CLOB({})", sql())),
        "XMLTYPE" => compared(format!("XMLSERIALIZE(CONTENT {name} AS CLOB NO INDENT)"), format!("TO_CLOB({})", sql())),
        _ => (name.to_owned(), typed_literal(type_name, value).unwrap_or_else(sql)),
    }
}

/// The definition of a table from its parts. The options can also tell its type, or that its rows are temporary.
pub(crate) fn table_sql(name: &str, body: &str, options: &str) -> String {
    let mut words = Words::new(Engine::Oracle, options);
    let of = if words.take("OF") {
        words.table();
        format!(" {}", words.text(0..words.at))
    } else {
        String::new()
    };
    let what = if words.has("ON COMMIT") { "GLOBAL TEMPORARY TABLE" } else { "TABLE" };
    format!("CREATE {what} {name}{of}{body} {}", words.rest()).trim_end().to_owned()
}
