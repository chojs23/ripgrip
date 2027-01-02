//! Looks for a value in many tables, when nobody knows the table or the column.

use crate::{ColumnInfo, Engine, ResultSet, Table, Value, copy::Family, edit, oracle, value::is_plain_number};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Match {
    #[default]
    Contains,
    Is,
    StartsWith,
    EndsWith,
    /// `%` stands for any text and `_` for one letter, unless there is a `\` in front.
    Pattern,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SearchedColumns {
    /// All but those with bytes.
    #[default]
    All,
    Text,
    Numbers,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DataSearch {
    pub text: String,
    pub how: Match,
    pub match_case: bool,
    pub columns: SearchedColumns,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Any,
    One,
    Letter(char),
}

impl DataSearch {
    /// Finds the rows that have it, as SQL for a `WHERE`. `None` if no column of the table can.
    pub fn condition(&self, engine: Engine, table: &Table) -> Option<String> {
        let tests = self.searched(engine, table).map(|(column, family)| self.test(engine, column, &family));
        let tests: Vec<_> = tests.collect();
        (!tests.is_empty()).then(|| tests.join(" OR "))
    }

    /// Returns one row more than the limit, which tells that there are others.
    pub fn statement(&self, engine: Engine, schema: &str, table: &Table, limit: usize) -> Option<String> {
        let condition = self.condition(engine, table)?;
        let rows = edit::table_query(engine, schema, &table.name, &condition, "");
        Some(match engine {
            Engine::SqlServer => rows.replacen("SELECT", &format!("SELECT TOP {}", limit + 1), 1),
            _ => format!("{rows}\n{}", edit::first_rows(engine, limit + 1)),
        })
    }

    /// The cells that have it, as row and column. This only is for the eyes: what the database
    /// takes for the same letter can be more than this knows.
    pub fn found(&self, engine: Engine, table: &Table, result: &ResultSet) -> Vec<(usize, usize)> {
        let names: Vec<&str> = self.searched(engine, table).map(|(column, _)| column.name.as_str()).collect();
        let columns = result.columns.iter().enumerate();
        let columns: Vec<usize> =
            columns.filter(|(_, column)| names.contains(&column.name.as_str())).map(|(index, _)| index).collect();
        let parts = self.parts();
        let rows = result.rows.iter().enumerate();
        rows.flat_map(|(row, values)| {
            let is_found = |column: &&usize| self.is_in(&parts, &values[**column]);
            columns.iter().filter(is_found).map(move |column| (row, *column)).collect::<Vec<_>>()
        })
        .collect()
    }

    /// A server has to read each column of each row. So this leaves out what cannot have the text.
    fn searched<'a>(&'a self, engine: Engine, table: &'a Table) -> impl Iterator<Item = (&'a ColumnInfo, Family)> {
        let only = |more: &str| self.text.chars().all(|letter| letter.is_ascii_digit() || more.contains(letter));
        // In a pattern, these two are no letters.
        let (number, time) = match self.how {
            Match::Pattern => (only("+-.eE%_\\"), only("+-:. %_\\")),
            _ => (only("+-.eE"), only("+-:. ")),
        };
        // SQLite takes a text for a column of numbers.
        let is_strict = engine != Engine::Sqlite;
        // An object of Oracle has no text.
        let has_text =
            move |column: &&ColumnInfo| engine != Engine::Oracle || oracle::can_be_compared(&column.type_name);
        let families =
            table.columns.iter().filter(has_text).map(move |column| (column, Family::of(engine, &column.type_name)));
        families.filter(move |(_, family)| {
            let is_wanted = match self.columns {
                SearchedColumns::All => true,
                SearchedColumns::Text => !family.is_number() && !family.is_time() && *family != Family::Bool,
                SearchedColumns::Numbers => family.is_number(),
            };
            let can_have = !is_strict || (number || !family.is_number()) && (time || !family.is_time());
            !self.text.is_empty() && is_wanted && can_have && *family != Family::Bytes
        })
    }

    fn test(&self, engine: Engine, column: &ColumnInfo, family: &Family) -> String {
        // The cell of a `char(5)` has spaces at its end, but as a text the server leaves them out.
        let text = self.text.trim_end_matches(' ');
        let is_shorter = !text.is_empty() && text.len() < self.text.len();
        if is_shorter && matches!(family, Family::Char(_)) && self.how != Match::Pattern {
            return DataSearch { text: text.to_owned(), ..self.clone() }.test(engine, column, family);
        }
        let like = self.like(engine, column, family);
        // As a text, a server can write one of these with other digits than its cell has.
        let is_float =
            matches!(family, Family::Float | Family::Double) || engine == Engine::Sqlite && family.is_number();
        if !is_float || self.how == Match::Pattern || !is_plain_number(&self.text) {
            return like;
        }
        let number = Value::Number(self.text.clone());
        format!("({like} OR {})", edit::compare(engine, &column.name, &column.type_name, "=", &number))
    }

    fn like(&self, engine: Engine, column: &ColumnInfo, family: &Family) -> String {
        let name = edit::quote(engine, &column.name);
        let literal = |text: String| edit::literal(engine, &Value::Text(text));
        // As a number, 12.5 is also 12.50, and an index can help. The others are not exact.
        if self.how == Match::Is
            && matches!(family, Family::Integer(_) | Family::Decimal(_))
            && is_plain_number(&self.text)
        {
            return format!("{name} = {}", self.text);
        }
        let parts = self.parts();
        let like = |operator: &str| match engine {
            // The `ESCAPE` came late, and without it the sign is a backslash.
            Engine::ClickHouse => format!("{operator} {}", literal(to_like(&parts, '\\'))),
            _ => format!("{operator} {} ESCAPE '!'", literal(to_like(&parts, '!'))),
        };
        if engine == Engine::SqlServer {
            // There a pattern can also have a choice of letters, as in `[a-f]`.
            let pattern = literal(to_like(&parts, '!').replace('[', "!["));
            let case = if self.match_case { "CS" } else { "CI" };
            let base = column.type_name.split('(').next().unwrap_or_default();
            // Otherwise it writes `Feb 29 2024 11:59PM`, two digits of four, a 1, and the spaces that fill a column.
            let text = match base.to_ascii_lowercase().as_str() {
                "datetime" => format!("CONVERT(nvarchar(max), {name}, 121)"),
                "smalldatetime" => format!("CONVERT(nvarchar(max), {name}, 120)"),
                "money" | "smallmoney" => format!("CONVERT(nvarchar(max), {name}, 2)"),
                "bit" => format!("CASE {name} WHEN 1 THEN 'true' WHEN 0 THEN 'false' END"),
                "char" | "nchar" => format!("RTRIM({name})"),
                _ => format!("CAST({name} AS nvarchar(max))"),
            };
            return format!("{text} COLLATE Latin1_General_100_{case}_AS_SC LIKE {pattern} ESCAPE '!'");
        }
        if engine == Engine::Oracle {
            let text = oracle::shown_text(&name, &column.type_name);
            return match self.match_case {
                true => format!("{text} {}", like("LIKE")),
                false => {
                    format!("UPPER({text}) LIKE UPPER({}) ESCAPE '!'", literal(to_like(&parts, '!')))
                }
            };
        }
        // As a text, an address gets a netmask.
        let is_address = engine.is_postgres_like() && column.type_name == "inet";
        let name = if is_address { format!("abbrev({name})") } else { name };
        match engine {
            Engine::Mysql => {
                // As a text, its bits would be letters.
                let is_bits = column.type_name.starts_with("bit");
                let name = if is_bits { format!("({name} + 0)") } else { name };
                // Without its case, MySQL takes every emoji for the same letter.
                let is_exact = self.match_case || self.text.chars().any(|letter| letter > '\u{ffff}');
                let collation = if is_exact { "utf8mb4_bin" } else { "utf8mb4_general_ci" };
                format!("CAST({name} AS CHAR CHARACTER SET utf8mb4) COLLATE {collation} {}", like("LIKE"))
            }
            Engine::Sqlite if self.match_case => format!("CAST({name} AS TEXT) GLOB {}", literal(to_glob(&parts))),
            Engine::Sqlite => format!("CAST({name} AS TEXT) {}", like("LIKE")),
            // A cast of a value that may be missing fails there.
            Engine::ClickHouse => {
                format!("toString({name}) {}", like(if self.match_case { "LIKE" } else { "ILIKE" }))
            }
            _ if self.match_case => format!("CAST({name} AS text) {}", like("LIKE")),
            _ => format!("CAST({name} AS text) {}", like("ILIKE")),
        }
    }

    fn parts(&self) -> Vec<Part> {
        let letters = || self.text.chars().map(Part::Letter);
        let any = || std::iter::once(Part::Any);
        match self.how {
            Match::Contains => any().chain(letters()).chain(any()).collect(),
            Match::Is => letters().collect(),
            Match::StartsWith => letters().chain(any()).collect(),
            Match::EndsWith => any().chain(letters()).collect(),
            Match::Pattern => {
                let (mut parts, mut letters) = (Vec::new(), self.text.chars().peekable());
                while let Some(letter) = letters.next() {
                    parts.push(match letter {
                        '%' => Part::Any,
                        '_' => Part::One,
                        '\\' => Part::Letter(letters.next_if(|next| "%_\\".contains(*next)).unwrap_or(letter)),
                        _ => Part::Letter(letter),
                    });
                }
                parts
            }
        }
    }

    fn is_in(&self, parts: &[Part], value: &Value) -> bool {
        let (Some(text), false) = (value.display(), matches!(value, Value::Bytes(_))) else { return false };
        if self.how == Match::Is
            && let (Value::Number(number), Ok(wanted)) = (value, self.text.parse::<f64>())
        {
            return number.parse() == Ok(wanted);
        }
        if self.match_case {
            return fits(parts, &text.chars().collect::<Vec<_>>());
        }
        let lower = |part: &Part| match part {
            Part::Letter(letter) => letter.to_lowercase().map(Part::Letter).collect(),
            other => vec![*other],
        };
        let parts: Vec<Part> = parts.iter().flat_map(lower).collect();
        fits(&parts, &text.chars().flat_map(char::to_lowercase).collect::<Vec<_>>())
    }
}

fn to_like(parts: &[Part], escape: char) -> String {
    let mut pattern = String::new();
    for part in parts {
        match part {
            Part::Any => pattern.push('%'),
            Part::One => pattern.push('_'),
            Part::Letter(letter) => {
                if ['%', '_', escape].contains(letter) {
                    pattern.push(escape);
                }
                pattern.push(*letter);
            }
        }
    }
    pattern
}

fn to_glob(parts: &[Part]) -> String {
    let part = |part: &Part| match part {
        Part::Any => "*".into(),
        Part::One => "?".into(),
        Part::Letter(letter) if "*?[".contains(*letter) => format!("[{letter}]"),
        Part::Letter(letter) => letter.to_string(),
    };
    parts.iter().map(part).collect::<String>()
}

fn fits(parts: &[Part], text: &[char]) -> bool {
    let (mut part, mut letter) = (0, 0);
    // The last `Any`, and how many letters it takes so far.
    let mut any: Option<(usize, usize)> = None;
    while letter < text.len() {
        match parts.get(part) {
            Some(Part::Any) => {
                any = Some((part, letter));
                part += 1;
            }
            Some(Part::One) => (part, letter) = (part + 1, letter + 1),
            Some(Part::Letter(wanted)) if *wanted == text[letter] => (part, letter) = (part + 1, letter + 1),
            _ => {
                let Some((at, taken)) = any else { return false };
                any = Some((at, taken + 1));
                (part, letter) = (at + 1, taken + 1);
            }
        }
    }
    parts[part..].iter().all(|part| *part == Part::Any)
}
