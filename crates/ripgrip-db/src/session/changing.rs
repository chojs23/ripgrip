//! Whether a statement may change something besides its own session, so that the user can be asked first.
//!
//! In doubt it does. A question too many does no harm, but the user relies on none being left out. What the
//! query of a view calls, or an operator, cannot be seen from here.

use std::borrow::Cow;

use ripgrip_sql::{
    Effect, StatementKind, TYPES, Token, TokenKind, functions,
    outline::{Outline, Role},
    redis_command, split, statement_kind, tokenize, tsql, unquote,
};

use super::{mongodb, reader::only_reading};
use crate::{DbError, Engine};

/// Why a statement does not run on a read-only data source, if the server would let it through.
///
/// The servers refuse to change tables in such a session. But they do not count the settings of the server, the work
/// of other sessions, replication and the care of tables as changes.
pub(super) fn refusal(sql: &str, engine: Engine) -> Option<DbError> {
    const POSTGRES: &[&str] = &[
        "ALTER SYSTEM",
        "ANALYSE",
        "ANALYZE",
        "CANCEL",
        "CHECKPOINT",
        "CLUSTER",
        "COMMIT PREPARED",
        // It can write a file on the server, or start a program there.
        "COPY",
        "CREATE SCHEDULE",
        "CREATE STATISTICS",
        "EXPORT",
        "PAUSE",
        "PREPARE TRANSACTION",
        "REINDEX",
        "RESUME",
        "ROLLBACK PREPARED",
        "UNLOAD",
        "VACUUM",
    ];
    // `ANALYZE SELECT` only explains a query in MariaDB.
    const MYSQL: &[&str] = &[
        "ANALYZE LOCAL",
        "ANALYZE NO_WRITE_TO_BINLOG",
        "ANALYZE TABLE",
        "ANALYZE TABLES",
        "BACKUP",
        "BINLOG",
        "CACHE INDEX",
        "CHANGE",
        "CLONE",
        "FLUSH",
        "KILL",
        "LOCK INSTANCE",
        "PURGE",
        "RESET",
        "RESTART",
        "SET DEFAULT",
        "SHUTDOWN",
        "START ALL",
        "START GROUP_REPLICATION",
        "START REPLICA",
        "START SLAVE",
        "STOP",
        "XA BEGIN",
        "XA COMMIT",
        "XA ROLLBACK",
        "XA START",
    ];
    // A read-only transaction only looks after the tables, and not after other files.
    const DUCKDB: &[&str] = &[
        "ATTACH",
        "CALL",
        "CHECKPOINT",
        "COPY",
        "CREATE OR REPLACE PERSISTENT SECRET",
        "CREATE PERSISTENT SECRET",
        "DROP PERSISTENT SECRET",
        "EXPORT",
        "FORCE",
        "IMPORT",
        "INSTALL",
        "PRAGMA FORCE_CHECKPOINT",
        "UPDATE EXTENSIONS",
        "VACUUM",
    ];
    // Its mode for reading only looks after tables and settings.
    const CLICKHOUSE: &[&str] = &["BACKUP", "KILL", "RESTORE"];
    let refused = match engine {
        Engine::Postgres | Engine::Cockroach | Engine::Redshift => POSTGRES,
        Engine::DuckDb => DUCKDB,
        Engine::Mysql => MYSQL,
        Engine::ClickHouse => CLICKHOUSE,
        Engine::Oracle => &[],
        _ => return None,
    };
    let sql = &*uncovered(sql, engine);
    // With another delimiter, several statements can come as one text.
    split(sql, engine.dialect()).into_iter().find_map(|statement| {
        let words = Words::new(&sql[statement.range.clone()], engine);
        let starts = words.starts();
        let refused_at = |start: usize| {
            let is_word = |(index, word)| words.is(start + index, &[word]);
            let found = refused.iter().find(|refused| refused.split(' ').enumerate().all(is_word))?;
            Some((start, (*found).to_owned()))
        };
        let (start, found) = starts.iter().find_map(|start| refused_at(*start)).unzip();
        let start = start.unwrap_or(starts[0]);
        let what = match found {
            Some(refused) => refused,
            None if engine == Engine::Mysql && words.set_for_everybody(start) => "SET GLOBAL".into(),
            None if engine == Engine::Mysql && words.write_a_file() => "INTO OUTFILE".into(),
            None if engine == Engine::Oracle => words.more_than_a_query()?,
            None => return None,
        };
        Some(DbError {
            position: words.tokens.get(start).map(|token| statement.range.start + token.start),
            ..DbError::query(format!("The data source is read-only, so {what} does not run"))
        })
    })
}

/// MySQL runs what is in `/*!40101 … */`. With blanks in the place of these signs, all words stay where they are.
fn uncovered(sql: &str, engine: Engine) -> Cow<'_, str> {
    if engine != Engine::Mysql || !["/*!", "/*M!"].iter().any(|sign| sql.contains(sign)) {
        return sql.into();
    }
    let mut open = sql.to_owned();
    for token in tokenize(sql, engine.dialect()).iter().filter(|token| token.kind == TokenKind::Comment) {
        let comment = &sql[token.range()];
        let Some(text) = comment.strip_prefix("/*!").or_else(|| comment.strip_prefix("/*M!")) else { continue };
        let text = text.trim_start_matches(|letter: char| letter.is_ascii_digit());
        let start = token.end - text.len();
        let end = token.end - if text.ends_with("*/") { 2 } else { 0 };
        for signs in [token.start..start, end..token.end] {
            open.replace_range(signs.clone(), &" ".repeat(signs.len()));
        }
    }
    open.into()
}

pub fn may_change(text: &str, engine: Engine) -> bool {
    split(text, engine.dialect()).into_iter().any(|statement| changes(&text[statement.range], engine))
}

fn changes(sql: &str, engine: Engine) -> bool {
    match engine {
        Engine::Redis => {
            let command = redis_command(sql.split_ascii_whitespace());
            command.is_none_or(|command| command.effect == Effect::Writes)
        }
        Engine::DynamoDb => statement_kind(sql, engine.dialect()) != StatementKind::Query,
        Engine::MongoDb => mongodb::may_change(sql),
        Engine::SqlServer => {
            let words = Words::new(sql, engine);
            // A sequence never gives the same number again, and the others lock rows or take them out of a queue.
            let more =
                |index| words.is(index, &["RECEIVE", "TABLOCKX", "UPDLOCK", "XLOCK"]) || words.is_next_value(index);
            tsql::change(sql).is_some() || (0..words.tokens.len()).any(more)
        }
        Engine::Postgres
        | Engine::Cockroach
        | Engine::Redshift
        | Engine::Mysql
        | Engine::Oracle
        | Engine::Sqlite
        | Engine::DuckDb
        | Engine::ClickHouse => {
            let open = uncovered(sql, engine);
            let words = Words::new(&open, engine);
            if words.is(0, &["EXPLAIN", "DESCRIBE", "DESC"]) {
                return words.explained_changes();
            }
            let only_reads =
                || only_reading(sql, engine).is_ok() && !words.hide_a_write() && !calls_unknown(sql, engine);
            !words.only_steer() && !only_reads()
        }
    }
}

struct Words<'a> {
    sql: &'a str,
    tokens: Vec<Token>,
    engine: Engine,
}

impl<'a> Words<'a> {
    fn new(sql: &'a str, engine: Engine) -> Self {
        let tokens = tokenize(sql, engine.dialect()).into_iter().filter(|token| !token.is_trivia()).collect();
        Self { sql, tokens, engine }
    }

    fn word(&self, index: usize) -> &'a str {
        self.tokens.get(index).map_or("", |token| &self.sql[token.range()])
    }

    fn is(&self, index: usize, any: &[&str]) -> bool {
        any.iter().any(|word| word.eq_ignore_ascii_case(self.word(index)))
    }

    /// The same for a name, which can have quotes.
    fn names(&self, index: usize, name: &str) -> bool {
        self.word(index).trim_matches('"').eq_ignore_ascii_case(name)
    }

    /// Where the statement itself starts, as in `SET STATEMENT max_statement_time = 1 FOR SELECT …` of MariaDB.
    fn start(&self) -> usize {
        let has_settings = self.engine == Engine::Mysql && self.is(0, &["SET"]) && self.is(1, &["STATEMENT"]);
        let start = || (2..self.tokens.len()).find(|index| self.is(*index, &["FOR"]));
        has_settings.then(start).flatten().map_or(0, |index| index + 1)
    }

    /// Where the statement starts, and for DuckDB also those inside of it that run with it or are kept to run later: in
    /// `EXPLAIN (ANALYZE) COPY …`, `PREPARE p AS COPY …` and `WITH f AS (COPY …) …`.
    fn starts(&self) -> Vec<usize> {
        let mut starts = vec![self.start()];
        if self.engine != Engine::DuckDb {
            return starts;
        }
        let find = |from: usize, word: &str| (from..self.tokens.len()).find(|index| self.is(*index, &[word]));
        let mut at = 0;
        while let Some(next) = match &*self.word(at).to_ascii_uppercase() {
            "EXPLAIN" => {
                let options = if self.is(at + 1, &["ANALYZE"]) { at + 2 } else { at + 1 };
                if self.word(options) == "(" { find(options, ")").map(|end| end + 1) } else { Some(options) }
            }
            "PREPARE" => find(at, "AS").map(|index| index + 1),
            _ => None,
        } {
            starts.push(next);
            at = next;
        }
        let is_named_query = |index: &usize| self.is(index - 2, &["AS", "MATERIALIZED"]) && self.word(index - 1) == "(";
        starts.extend((2..self.tokens.len()).filter(is_named_query));
        starts
    }

    /// Whether this is a `SET` of MySQL that is not only about the session. It may read what is set for all.
    fn set_for_everybody(&self, start: usize) -> bool {
        let mut depth = 0;
        self.is(start, &["SET"])
            && (start + 1..self.tokens.len()).any(|index| {
                match self.word(index) {
                    "(" => depth += 1,
                    ")" => depth -= 1,
                    _ => {}
                }
                let is_target = depth == 0 && (index == start + 1 || self.is(index - 1, &[","]));
                is_target
                    && (self.is(index, &["GLOBAL", "PERSIST", "PERSIST_ONLY"])
                        || self.is(index, &["@"]) && self.is(index + 1, &["@GLOBAL", "@PERSIST", "@PERSIST_ONLY"]))
            })
    }

    fn write_a_file(&self) -> bool {
        (1..self.tokens.len()).any(|index| self.is(index, &["OUTFILE", "DUMPFILE"]) && self.is(index - 1, &["INTO"]))
    }

    /// What a statement of Oracle does besides reading. Before version 23, nothing on the server makes a whole session
    /// read-only, so the statement has to look like one that reads.
    fn more_than_a_query(&self) -> Option<String> {
        let first = (0..self.tokens.len()).find(|index| !self.is(*index, &["("]))?;
        let word = self.word(first).to_ascii_uppercase();
        // The server lets others write in any other transaction.
        if word == "SET" && self.is(1, &["TRANSACTION"]) && !(self.is(2, &["READ"]) && self.is(3, &["ONLY"])) {
            return Some("SET TRANSACTION".into());
        }
        if first == 0 && (self.only_steer() || word == "EXPLAIN") {
            return None;
        }
        if !matches!(&*word, "SELECT" | "WITH") {
            return Some(word);
        }
        let has_routine = self.is(first + 1, &["FUNCTION", "PROCEDURE"]).then(|| "WITH FUNCTION".to_owned());
        let locks = |index: usize| self.is(index, &["FOR"]) && self.is(index + 1, &["UPDATE"]);
        let counts = |index: usize| self.word(index) == "." && self.names(index + 1, "NEXTVAL");
        has_routine
            .or_else(|| (0..self.tokens.len()).any(locks).then(|| "FOR UPDATE".to_owned()))
            .or_else(|| (0..self.tokens.len()).any(counts).then(|| "NEXTVAL".to_owned()))
    }

    fn is_next_value(&self, index: usize) -> bool {
        self.is(index, &["NEXT"]) && self.is(index + 1, &["VALUE"]) && self.is(index + 2, &["FOR"])
    }

    /// Whether the statement is only about the session: its transaction, its settings, or what it has open.
    fn only_steer(&self) -> bool {
        let is_postgres_like = self.engine.is_postgres_like();
        match &*self.word(0).to_ascii_uppercase() {
            // There, this starts a block.
            // On its own, it is how this app opens a transaction. Otherwise, it is a block.
            "BEGIN" if self.engine == Engine::Oracle => self.tokens.len() == 1,
            // The session itself is read-only, and stays so.
            "ALTER" => {
                let is_about_reading = |index: usize| self.names(index, "READ_ONLY");
                let is_steering = self.engine == Engine::Oracle && self.is(1, &["SESSION"]);
                is_steering && !(0..self.tokens.len()).any(is_about_reading)
            }
            // `BEGIN NOT ATOMIC` starts a block of MariaDB, with other statements in it.
            "BEGIN" => !self.is(2, &["ATOMIC"]),
            "ABORT" | "END" | "RELEASE" | "SAVEPOINT" | "USE" => true,
            // This ends the transaction of another session.
            "COMMIT" | "ROLLBACK" => !self.is(1, &["PREPARED"]) && !self.names_a_transaction(),
            // A replica starts like this too.
            "START" => self.is(1, &["TRANSACTION"]),
            // What is prepared only runs with `EXECUTE`. A prepared transaction keeps its locks without a session.
            "DEALLOCATE" | "PREPARE" => !self.is(1, &["TRANSACTION"]),
            "SET" => {
                !self.is(1, &["CLUSTER", "DEFAULT", "PASSWORD", "STATEMENT"])
                    && !self.set_for_everybody(0)
                    && !calls_unknown(self.sql, self.engine)
            }
            "RESET" => is_postgres_like && !self.is(1, &["CLUSTER"]),
            "CLOSE" | "DISCARD" | "FETCH" | "LISTEN" | "MOVE" | "UNLISTEN" => is_postgres_like,
            "ATTACH" | "DETACH" => self.engine == Engine::Sqlite,
            "PRAGMA" if self.engine == Engine::DuckDb => !self.is(2, &["="]) && !self.is(1, &["FORCE_CHECKPOINT"]),
            "PRAGMA" => self.engine == Engine::Sqlite && !self.pragma_changes(),
            _ => false,
        }
    }

    /// As in `COMMIT FORCE '22.57.53'` of Oracle.
    fn names_a_transaction(&self) -> bool {
        self.engine == Engine::Oracle && (0..self.tokens.len()).any(|index| self.is(index, &["FORCE"]))
    }

    /// `PRAGMA main.user_version = 5` stays in the file, `PRAGMA foreign_keys = on` is for this connection.
    fn pragma_changes(&self) -> bool {
        const CONNECTION: &[&str] = &[
            "automatic_index",
            "busy_timeout",
            "cache_size",
            "case_sensitive_like",
            "defer_foreign_keys",
            "foreign_keys",
            "ignore_check_constraints",
            "mmap_size",
            "query_only",
            "read_uncommitted",
            "recursive_triggers",
            "synchronous",
            "temp_store",
            "threads",
        ];
        let name = if self.is(2, &["."]) { 3 } else { 1 };
        let word = self.word(name).to_ascii_lowercase();
        let has_value = self.is(name + 1, &["=", "("]);
        // These take the name of a table or an index.
        let tells = ["_check", "_info", "_list", "_xinfo"].iter().any(|end| word.ends_with(end));
        match has_value {
            true => !tells && !CONNECTION.contains(&&*word),
            false => matches!(&*word, "incremental_vacuum" | "optimize" | "wal_checkpoint"),
        }
    }

    /// With `ANALYZE`, a statement runs to be explained. SQLite never does that.
    fn explained_changes(&self) -> bool {
        const STARTS: &[&str] = &[
            "COPY", "CREATE", "DELETE", "EXECUTE", "FROM", "INSERT", "MERGE", "REPLACE", "SELECT", "TABLE", "UPDATE",
            "UPSERT", "VALUES", "WITH",
        ];
        let start = (1..self.tokens.len()).find(|index| self.is(*index, STARTS)).unwrap_or(self.tokens.len());
        let runs = (1..start).any(|index| self.is(index, &["ANALYZE", "ANALYSE"]));
        runs && self.engine != Engine::Sqlite
            && self.tokens.get(start).is_none_or(|token| changes(&self.sql[token.start..], self.engine))
    }

    /// CockroachDB reads from other statements as from a table: `SELECT * FROM [DELETE FROM orders RETURNING id]`.
    fn hide_a_write(&self) -> bool {
        const READING: &[&str] = &["EXPLAIN", "SELECT", "SHOW", "TABLE", "VALUES", "WITH"];
        let is_hidden = |index: usize| match self.word(index) {
            "[" => self.is(index.wrapping_sub(1), &["FROM", "JOIN", ","]) && !self.is(index + 1, READING),
            "(" => self.is(index + 1, &["UPSERT"]),
            _ => false,
        };
        self.engine == Engine::Cockroach && (0..self.tokens.len()).any(is_hidden)
    }
}

/// Whether a statement calls something that may do more than compute, such as a routine of the user.
fn calls_unknown(sql: &str, engine: Engine) -> bool {
    // There are no routines in SQLite, and its functions change nothing. Those of a user in ClickHouse only compute.
    if matches!(engine, Engine::Sqlite | Engine::ClickHouse) {
        return false;
    }
    // A macro of DuckDB is only a query. What changes something is a function of its own.
    if engine == Engine::DuckDb {
        let does_more = |token: &Token| {
            let name = unquote(&sql[token.range()]).to_ascii_lowercase();
            matches!(&*name, "nextval" | "setval" | "checkpoint" | "force_checkpoint")
        };
        return tokenize(sql, engine.dialect()).iter().any(does_more);
    }
    // The next number of a sequence is no call there, and a query can bring a function of its own.
    if engine == Engine::Oracle {
        let words = Words::new(sql, engine);
        let does_more = |index: usize| {
            words.is(index, &["NEXTVAL"])
                || words.is(index, &["WITH"]) && words.is(index + 1, &["FUNCTION", "PROCEDURE"])
        };
        if (0..words.tokens.len()).any(does_more) {
            return true;
        }
    }
    let (all, dialect) = (0..sql.len(), engine.dialect());
    let outline = Outline::new(sql, all.clone(), dialect).or_else(|| Outline::of_expression(sql, all, dialect));
    let Some(outline) = outline else { return true };
    let is_in = |index: usize, words: &str| words.split_whitespace().any(|word| outline.is(index, word));
    // Behind a value, `OVER (` is syntax. In place of one it is a call, but not in MySQL, which reserves these words.
    let is_syntax = |index: usize| {
        let is_value = index > 0 && is_in(index - 1, BEFORE_VALUES);
        is_in(index, SYNTAX) || is_in(index, BEHIND_VALUES) && (engine == Engine::Mysql || !is_value)
    };
    let is_unknown = |index: usize| {
        let before = index.wrapping_sub(1);
        let is_of_user = outline.is(before, ".") && !outline.is(before.wrapping_sub(1), "pg_catalog");
        // Most keywords can be the name of a routine as well.
        let is_keyword = outline.tokens[index].kind == TokenKind::Keyword;
        let is_call = (outline.is_name(index) || is_keyword && (is_of_user || !is_syntax(index)))
            && outline.is(index + 1, "(")
            && outline.role(index) == Role::Used
            // A type follows, as in `total::numeric(8, 2)`, or another name.
            && !outline.is_any(before, &["::", ":::", "AS"]);
        // In quotes, `"Reverse"` is not the function `reverse`.
        let is_quoted = outline.tokens[index].kind == TokenKind::QuotedIdent;
        let name = if is_quoted { outline.name(index) } else { outline.str(index).to_lowercase() };
        is_call && (is_of_user || !only_computes(&name, engine))
    };
    (0..outline.tokens.len()).any(is_unknown)
}

fn only_computes(name: &str, engine: Engine) -> bool {
    let more = match engine {
        Engine::Mysql => MYSQL,
        Engine::Oracle => ORACLE,
        _ => POSTGRES,
    };
    let mut computing = BOTH.split_whitespace().chain(more.split_whitespace());
    // No transaction gives back the number of a sequence.
    !matches!(name, "nextval" | "setval")
        // The reader has already looked at those of PostgreSQL.
        && (engine.is_postgres_like() && name.starts_with("pg_")
            || name.strip_prefix("st_").is_some_and(|name| MAPS.split_whitespace().any(|known| known == name))
            || TYPES.contains(&name)
            || computing.any(|known| known == name)
            || engine == Engine::Cockroach && matches!(name, "if" | "iferror" | "iserror")
            || functions(engine.dialect()).any(|function| function.name == name))
}

/// The keywords that can be in front of a parenthesis without a call. No routine can have such a name without quotes.
const SYNTAX: &str = "
    ALL AND ANY AS BETWEEN CASE CAST DISTINCT ELSE EXCEPT EXISTS FETCH FOR FROM GROUP HAVING IN INTERSECT INTERVAL
    LATERAL LIMIT MINUS NOT OFFSET ON OR QUALIFY ROW SELECT TABLE THEN TO UNION USING VALUES WHEN WHERE WITH
";

/// The same for keywords that can also be the name of a routine.
const BEHIND_VALUES: &str = "BY COLLATE ESCAPE FILTER ILIKE INDEX JOIN KEY LIKE MATERIALIZED OVER PARTITION";

const BEFORE_VALUES: &str = "
    , ( [ = < > <= >= <> != + - * / % || AND BY CASE DISTINCT ELSE FROM HAVING IN JOIN LATERAL LIKE ON OR SELECT THEN
    WHEN WHERE
";

/// What PostgreSQL and MySQL have besides the [`functions`] of everyday queries. Some are only words in front of a
/// parenthesis.
const BOTH: &str = "
    acos any_value ascii asin atan atan2 bit_and bit_count bit_length bit_or bit_xor ceiling character_length
    cos cot current_time current_timestamp degrees grouping localtime localtimestamp log octet_length pi pow
    radians regexp_count regexp_instr rollup session_user sin some stddev stddev_pop stddev_samp substr tan
    var_pop var_samp variance version
";

/// Those of PostGIS and MySQL that work with shapes, without the `st_` in front.
const MAPS: &str = "
    3dclosestpoint 3ddistance 3ddwithin 3dextent 3dintersects 3dlength 3dmakebox 3dperimeter addpoint affine
    angle area asbinary asencodedpolyline asewkb asewkt asgeobuf asgeojson asgml ashexewkb askml
    aslatlontext asmvt asmvtgeom assvg astext astwkb aswkb aswkt asx3d azimuth boundary boundingdiagonal
    buffer buffer_strategy buildarea centroid chaikinsmoothing cleancoords closestpoint clusterdbscan
    clusterintersecting clusterkmeans clusterwithin collect collectionextract collectionhomogenize
    concavehull contains containsproperly convexhull coorddim coveredby covers crosses curvetoline
    delaunaytriangles difference dimension disjoint distance distance_sphere distancesphere distancespheroid
    dump dumppoints dumprings dumpsegments dwithin endpoint envelope equals expand extent exteriorring
    filterbym flipcoordinates force2d force3d force3dm force3dz force4d forcecollection forcecurve
    forcepolygonccw forcepolygoncw forcerhr frechetdistance generatepoints geogfromtext geogfromwkb
    geographyfromtext geohash geomcollfromtext geomcollfromwkb geometricmedian geometrycollectionfromtext
    geometryfromtext geometryn geometrytype geomfromewkb geomfromewkt geomfromgeohash geomfromgeojson
    geomfromgml geomfromkml geomfromtext geomfromtwkb geomfromwkb hasarc hausdorffdistance hexagon
    hexagongrid interiorringn interpolatepoint intersection intersects isclosed iscollection isempty
    ispolygonccw ispolygoncw isring issimple isvalid isvaliddetail isvalidreason latfromgeohash latitude
    length length2d lengthspheroid linecrossingdirection linefromencodedpolyline linefrommultipoint
    linefromtext linefromwkb lineinterpolatepoint lineinterpolatepoints linelocatepoint linemerge
    linestringfromtext linestringfromwkb linesubstring linetocurve locatealong locatebetween longestline
    longfromgeohash longitude m makebox2d makeenvelope makeline makepoint makepointm makepolygon makevalid
    maxdistance memsize memunion minimumboundingcircle minimumboundingradius minimumclearance mlinefromtext
    mlinefromwkb mpointfromtext mpointfromwkb mpolyfromtext mpolyfromwkb multi multilinestringfromtext
    multipointfromtext multipolygonfromtext ndims node normalize npoints nrings numgeometries
    numinteriorring numinteriorrings numpoints offsetcurve orderingequals orientedenvelope overlaps
    perimeter perimeter2d point pointatdistance pointfromgeohash pointfromtext pointfromwkb pointn
    pointonsurface points pointz polyfromtext polyfromwkb polygon polygonfromtext polygonfromwkb polygonize
    project quantizecoordinates reduceprecision relate relatematch removepoint removerepeatedpoints reverse
    rotate rotatex rotatey rotatez scale segmentize seteffectivearea setpoint setsrid sharedpaths
    shiftlongitude shortestline simplify simplifypreservetopology simplifyvw snap snaptogrid split square
    squaregrid srid startpoint subdivide summary swapordinates swapxy symdifference tileenvelope touches
    transform translate transscale triangulatepolygon unaryunion union validate voronoilines voronoipolygons
    within wrapx x xmax xmin y ymax ymin z zmax zmflag zmin
";

const ORACLE: &str = "
    add_months appendchildxml ascii asciistr bfilename bin_to_num bitand cardinality chartorowid chr cluster_id
    collect compose convert corr covar_pop covar_samp cume_dist current_date cv dbtimezone decode decompose deref
    dump empty_blob empty_clob existsnode extractvalue first first_value from_tz get hextoraw initcap instrb
    json_array json_arrayagg json_dataguide json_equal json_exists json_mergepatch json_object json_objectagg
    json_query json_scalar json_serialize json_table json_transform json_value last last_day lengthb listagg ln
    lnnvl localtimestamp lpad make_ref median months_between nanvl new_time next_day nls_charset_id nls_charset_name
    nls_initcap nls_lower nls_upper nlssort ntile numtodsinterval numtoyminterval nvl nvl2 ora_dst_affected ora_hash
    percent_rank percentile_cont percentile_disc rank ratio_to_report rawtohex rawtonhex ref regexp_like
    regexp_replace regexp_substr regr_slope remainder rowidtochar rpad scn_to_timestamp sessiontimezone sinh soundex
    standard_hash stats_mode substrb sys_connect_by_path sys_context sys_extract_utc sys_guid sys_typeid sys_xmlagg
    sysdate systimestamp tanh timestamp_to_scn to_approx_count_distinct to_binary_double to_binary_float to_blob
    to_boolean to_char to_clob to_date to_dsinterval to_lob to_multi_byte to_nchar to_nclob to_number to_single_byte
    to_timestamp to_timestamp_tz to_vector to_yminterval treat tz_offset uid unistr userenv validate_conversion value
    vector vector_distance vsize width_bucket xmlagg xmlattributes xmlcast xmlconcat xmlelement xmlexists xmlforest
    xmlparse xmlquery xmlroot xmlsequence xmlserialize xmltable xmltype
";

const POSTGRES: &str = "
    acosh array array_cat array_dims array_fill array_lower array_ndims array_positions array_prepend
    array_replace array_sample array_shuffle array_sort array_to_json array_upper asinh atanh bernoulli box cbrt
    chr circle clock_timestamp col_description convert_from convert_to corr cosd cosh covar_pop covar_samp crc32
    cube current_database current_query current_schema current_schemas currval date_add date_subtract daterange
    digest div enum_first enum_last enum_range every factorial first float8 format_type gcd gen_random_bytes
    generate_subscripts get_bit get_byte has_column_privilege has_database_privilege has_schema_privilege
    has_table_privilege hmac host inet_client_addr inet_server_addr int4 int4range int8 int8range isempty isfinite
    json_array_elements json_array_elements_text json_array_length json_build_array json_each json_each_text
    json_exists json_extract_path json_extract_path_text json_object json_object_agg json_object_keys
    json_populate_record json_populate_recordset json_query json_strip_nulls json_to_record json_to_recordset
    json_typeof json_value jsonb_extract_path jsonb_extract_path_text jsonb_insert jsonb_object jsonb_path_exists
    jsonb_path_match jsonb_path_query_array jsonb_path_query_first jsonb_populate_record jsonb_populate_recordset
    jsonb_set_lax jsonb_to_record jsonb_to_recordset justify_days justify_hours justify_interval lastval lcm log10
    lower_inc lower_inf make_time make_timestamp make_timestamptz masklen mode network num_nonnulls num_nulls
    numrange obj_description overlaps overlay parse_ident phraseto_tsquery plainto_tsquery point quote_ident
    quote_literal quote_nullable range_agg range_merge regexp_like regexp_split_to_array regexp_substr regr_slope
    scale set_bit set_byte sets setweight sha224 sha256 sha384 sha512 shobj_description similarity sind sinh
    statement_timestamp string_to_table system tand tanh timezone to_ascii to_hex to_regclass to_regtype
    transaction_timestamp trim_array trim_scale ts_headline ts_rank ts_rank_cd tsrange tstzrange txid_current
    unaccent unique_rowid upper_inc upper_inf uuid_generate_v4 uuidv4 uuidv7 varying websearch_to_tsquery
    word_similarity xmlelement xpath
";

const MYSQL: &str = "
    adddate addtime aes_decrypt aes_encrypt against benchmark bin charset collation columns compress conv
    convert crc32 current_date current_user dayofmonth default div export_set format_bytes from_base64 from_days
    get_format inet6_aton inet6_ntoa is_uuid isnull json_contains_path json_depth json_insert json_merge_patch
    json_merge_preserve json_overlaps json_pretty json_quote json_replace json_table json_type json_value lcase
    log10 log2 make_set makedate maketime match microsecond mid oct ord period_diff position quote random_bytes
    regexp rlike schema sha1 soundex space std strcmp subdate subtime sysdate system_user time_format to_base64
    to_seconds ucase uncompress user utc_date utc_time uuid_short weekofyear weight_string xor
";
