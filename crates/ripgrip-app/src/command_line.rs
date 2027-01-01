//! What the app does for somebody in a terminal, or for a script.

use std::{
    env,
    ffi::OsString,
    fmt,
    io::{self, Read as _, Write as _},
    ops::ControlFlow,
    path::{self, Path, PathBuf},
    process::ExitCode,
};

use ripgrip_db::{
    DataSource, Engine, ListedSource, Settings, SourceChange, Store, Versions, Wish, change_sources, code::check,
    keychain, text_search::files_in, wait_for_app,
};
use ripgrip_sql::{Style, format};
use serde::{Deserialize as _, Serialize};

use crate::{
    files::{MAX_SIZE, SqlFile},
    merge_dialog::DONE,
};

const HELP: &str = "\
ripgrip [--line NUMBER] [--wait] [FILE]...
    Opens files, folders, and databases of SQLite and DuckDB.
      --line NUMBER   Go to this line
      --wait          End when the files are closed

ripgrip diff FILE FILE
    Compares two files in the app.

ripgrip merge FILE FILE [BASE] OUTPUT
    Brings two versions of a file together in the app, and waits for it. BASE is what both were made from. Fails if
    nothing was saved. For Git: git config mergetool.ripgrip.cmd 'ripgrip merge \"$LOCAL\" \"$REMOTE\" \"$BASE\" \"$MERGED\"'

ripgrip inspect [--engine ENGINE] [--json] FILE...
    Lists the problems in SQL files, and in the .sql files of folders. Leaves out the inspections that are off in the
    settings. Fails if there is a warning. For -, reads from the standard input.

ripgrip format [--engine ENGINE] FILE...
    Formats SQL files with the code style of the settings. For -, reads from the standard input and writes to the
    standard output.
      --engine ENGINE  postgres (default), mysql, sqlserver, sqlite, duckdb, clickhouse,
                      oracle, cockroach or redshift

ripgrip sources
    Lists the data sources as JSON.

ripgrip sources add [--name NAME] URL
ripgrip sources change SOURCE [--name NAME] [--url URL]
ripgrip sources remove SOURCE
    Changes the data sources. SOURCE is a name or an id, and URL is like postgresql://user@host:5432/database.
";

/// The arguments cannot be understood, as other programs say it too.
const WRONG_USE: u8 = 2;

#[derive(Debug, PartialEq, Eq)]
enum Call {
    Start(Wish),
    Print(String),
    Merge(Versions),
    Format { engine: Engine, files: Vec<PathBuf> },
    Inspect { engine: Engine, as_json: bool, files: Vec<PathBuf> },
    List,
    Change(SourceChange),
}

/// Goes on with a wish for the app, or ends with what the process returns.
pub fn command(store: &Store) -> ControlFlow<ExitCode, Wish> {
    let call = match read(env::args_os().skip(1)) {
        Ok(call) => call,
        Err(problem) => {
            complain(&format!("{problem}\nSee ripgrip --help"));
            return ControlFlow::Break(ExitCode::from(WRONG_USE));
        }
    };
    let needed: Vec<&PathBuf> = match &call {
        Call::Start(Wish::Compare(files)) => files.iter().collect(),
        Call::Merge(Versions { sides, base, .. }) => sides.iter().chain(base).collect(),
        _ => Vec::new(),
    };
    if let Some(missing) = needed.into_iter().find(|file| !file.is_file()) {
        complain(&format!("There is no file {}", missing.display()));
        return ControlFlow::Break(ExitCode::FAILURE);
    }
    let done = match call {
        Call::Start(wish) => return ControlFlow::Continue(wish),
        Call::Print(text) => Ok(text),
        Call::Merge(versions) => match wait_for_app(store, &Wish::Merge(versions)) {
            Ok(answer) if answer == DONE => Ok(String::new()),
            Ok(_) => return ControlFlow::Break(ExitCode::FAILURE),
            Err(error) => Err(error.message),
        },
        Call::Inspect { engine, as_json, files } => {
            let found = store.load_settings().map_err(|error| error.message);
            match found.and_then(|settings| inspect_files(&files, engine, &settings)) {
                Ok(found) => {
                    let text = if as_json { json(&found) } else { found.iter().map(Found::to_string).collect() };
                    let _ = io::stdout().write_all(text.as_bytes());
                    let is_fine = found.iter().all(|found| found.is_hint);
                    return ControlFlow::Break(if is_fine { ExitCode::SUCCESS } else { ExitCode::FAILURE });
                }
                Err(problem) => Err(problem),
            }
        }
        Call::Format { engine, files } => {
            let style = store.load_settings().map_err(|error| error.message);
            style.and_then(|settings| format_files(&files, engine, settings.format))
        }
        Call::List => {
            let sources = store.load_sources().map_err(|error| error.message);
            sources.map(|sources| json(&sources.iter().map(ListedSource::from).collect::<Vec<_>>()))
        }
        Call::Change(change) => {
            let changed = change_sources(store, change, &*keychain());
            changed.map(|source| json(&source)).map_err(|error| error.message)
        }
    };
    ControlFlow::Break(match done {
        Ok(text) => {
            // Who reads this can stop at any time, as in `ripgrip sources | head`.
            let _ = io::stdout().write_all(text.as_bytes());
            ExitCode::SUCCESS
        }
        Err(problem) => {
            complain(&problem);
            ExitCode::FAILURE
        }
    })
}

fn complain(problem: &str) {
    let _ = writeln!(io::stderr(), "ripgrip: {problem}");
}

fn json(value: &impl serde::Serialize) -> String {
    serde_json::to_string_pretty(value).expect("it has only texts and numbers") + "\n"
}

// ----------------------------------------------------------------------------
// Arguments
// ----------------------------------------------------------------------------

/// The arguments after the command, apart from its options.
struct Arguments {
    rest: Vec<OsString>,
    options: Vec<(&'static str, String)>,
}

impl Arguments {
    /// `flags` stand alone, and `options` have a value.
    fn new(
        arguments: impl Iterator<Item = OsString>,
        flags: &[&'static str],
        options: &[&'static str],
    ) -> Result<Self, String> {
        let mut read = Self { rest: Vec::new(), options: Vec::new() };
        let mut arguments = arguments.peekable();
        while let Some(argument) = arguments.next() {
            let text = argument.to_string_lossy().into_owned();
            let (name, value) = text.split_once('=').map_or((&*text, None), |(name, value)| (name, Some(value)));
            if text == "--" {
                read.rest.extend(arguments);
                break;
            } else if let (Some(flag), None) = (flags.iter().find(|flag| **flag == name), value) {
                read.options.push((flag, String::new()));
            } else if let Some(option) = options.iter().find(|option| **option == name) {
                let value = value.map(str::to_owned);
                let value = value.or_else(|| Some(arguments.next()?.to_string_lossy().into_owned()));
                read.options.push((option, value.ok_or_else(|| format!("{name} needs a value"))?));
            } else if text.starts_with("--") {
                return Err(format!("There is no option {name}"));
            } else if text == "-" || !text.starts_with('-') {
                read.rest.push(argument);
            }
            // The desktop can start an app with some of its own, such as `-psn_0_12345`.
        }
        Ok(read)
    }

    fn take(&mut self, name: &str) -> Option<String> {
        let place = self.options.iter().position(|(option, _)| *option == name)?;
        Some(self.options.remove(place).1)
    }

    fn files(self) -> Result<Vec<PathBuf>, String> {
        self.rest.into_iter().map(|file| absolute(Path::new(&file))).collect()
    }

    fn texts<const COUNT: usize>(self, expected: &str) -> Result<[String; COUNT], String> {
        let texts: Vec<_> = self.rest.into_iter().map(|text| text.to_string_lossy().into_owned()).collect();
        texts.try_into().map_err(|_| format!("Expected {expected}"))
    }
}

/// The app that runs already has another working folder.
fn absolute(path: &Path) -> Result<PathBuf, String> {
    path::absolute(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn read(arguments: impl Iterator<Item = OsString>) -> Result<Call, String> {
    let mut arguments = arguments.peekable();
    let command = arguments.peek().map(|first| first.to_string_lossy().into_owned()).unwrap_or_default();
    match command.as_str() {
        "--help" | "-h" => Ok(Call::Print(HELP.into())),
        "--version" | "-V" => Ok(Call::Print(format!("ripgrip {}\n", env!("CARGO_PKG_VERSION")))),
        "diff" => {
            let files = Arguments::new(arguments.skip(1), &[], &[])?.files()?;
            let files = files.try_into().map_err(|_| "Expected two files".to_owned())?;
            Ok(Call::Start(Wish::Compare(files)))
        }
        "merge" => {
            let mut files = Arguments::new(arguments.skip(1), &[], &[])?.files()?;
            if !matches!(files.len(), 3 | 4) {
                return Err("Expected two files, perhaps their base, and the output".into());
            }
            let output = files.pop().expect("there are three");
            let base = (files.len() == 3).then(|| files.pop()).flatten();
            let sides = files.try_into().expect("two are left");
            Ok(Call::Merge(Versions { sides, base, output }))
        }
        "inspect" => {
            let mut arguments = Arguments::new(arguments.skip(1), &["--json"], &["--engine"])?;
            let as_json = arguments.take("--json").is_some();
            let engine = arguments.take("--engine").map_or(Ok(Engine::Postgres), |name| engine(&name))?;
            let files: Vec<_> = arguments.rest.into_iter().map(PathBuf::from).collect();
            if files.is_empty() { Err("Expected a file".into()) } else { Ok(Call::Inspect { engine, as_json, files }) }
        }
        "format" => {
            let mut arguments = Arguments::new(arguments.skip(1), &[], &["--engine"])?;
            let engine = arguments.take("--engine").map_or(Ok(Engine::Postgres), |name| engine(&name))?;
            let files: Vec<_> = arguments.rest.into_iter().map(PathBuf::from).collect();
            if files.is_empty() { Err("Expected a file".into()) } else { Ok(Call::Format { engine, files }) }
        }
        "sources" => sources(arguments.skip(1)),
        _ => {
            let mut arguments = Arguments::new(arguments, &["--wait"], &["--line"])?;
            let waits = arguments.take("--wait").is_some();
            let line = arguments.take("--line").map(|line| {
                let number = line.parse().ok().filter(|number| *number > 0);
                number.ok_or_else(|| format!("{line} is not the number of a line"))
            });
            Ok(Call::Start(Wish::Open { files: arguments.files()?, line: line.transpose()?, waits }))
        }
    }
}

fn sources(mut arguments: impl Iterator<Item = OsString>) -> Result<Call, String> {
    let Some(command) = arguments.next() else { return Ok(Call::List) };
    let command = command.to_string_lossy().into_owned();
    let change = match command.as_str() {
        "add" => {
            let mut arguments = Arguments::new(arguments, &[], &["--name"])?;
            let name = arguments.take("--name");
            let [url] = arguments.texts("one URL")?;
            SourceChange::Add { name, url: from_here(url)? }
        }
        "change" => {
            let mut arguments = Arguments::new(arguments, &[], &["--name", "--url"])?;
            let (name, url) = (arguments.take("--name"), arguments.take("--url").map(from_here).transpose()?);
            if name.is_none() && url.is_none() {
                return Err("Expected --name or --url".into());
            }
            let [source] = arguments.texts("one data source")?;
            SourceChange::Change { source, name, url }
        }
        "remove" => {
            let [source] = Arguments::new(arguments, &[], &[])?.texts("one data source")?;
            SourceChange::Remove { source }
        }
        _ => return Err(format!("There is no command sources {command}")),
    };
    Ok(Call::Change(change))
}

/// The file of a database can be given from the working folder on.
fn from_here(url: String) -> Result<String, String> {
    let mut source = DataSource::new(Engine::Sqlite);
    match source.read_url(&url) {
        Ok(_) if source.engine.is_file() => {
            source.database = absolute(Path::new(&source.database))?.display().to_string();
            Ok(source.url())
        }
        Ok(_) => Ok(url),
        Err(error) => Err(error.message),
    }
}

fn engine(name: &str) -> Result<Engine, String> {
    let name = serde::de::value::StrDeserializer::<serde::de::value::Error>::new(name);
    let engine = Engine::deserialize(name).ok().filter(|engine| engine.dialect().is_sql());
    engine.ok_or_else(|| {
        "The engine is postgres, mysql, sqlserver, sqlite, duckdb, clickhouse, oracle, cockroach or redshift".into()
    })
}

// ----------------------------------------------------------------------------
// Formatting
// ----------------------------------------------------------------------------

/// Returns what goes to the standard output.
fn format_files(files: &[PathBuf], engine: Engine, style: Style) -> Result<String, String> {
    let formatted = |mut text: String| {
        if let Some(edit) = format(&text, 0..0, engine.dialect(), style) {
            text.replace_range(edit.range, &edit.text);
        }
        text
    };
    let mut output = String::new();
    for path in files {
        if path.as_os_str() == "-" {
            let mut text = String::new();
            io::stdin().read_to_string(&mut text).map_err(|error| error.to_string())?;
            output += &formatted(text);
            continue;
        }
        let (mut file, text) = SqlFile::open(path.clone()).map_err(|error| error.message)?;
        let new = formatted(text.clone());
        // An unchanged file keeps its time, so that no build starts because of it.
        if new != text {
            file.write(&new).map_err(|error| error.message)?;
        }
    }
    Ok(output)
}

// ----------------------------------------------------------------------------
// Inspections
// ----------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Found {
    file: String,
    /// Counted from 1, and columns in letters.
    line: usize,
    column: usize,
    #[serde(rename = "hint")]
    is_hint: bool,
    /// Its name in the settings file.
    inspection: &'static str,
    message: String,
}

impl fmt::Display for Found {
    /// Like a compiler, so that editors find the place.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { file, line, column, is_hint, inspection, message } = self;
        let kind = if *is_hint { "hint" } else { "warning" };
        writeln!(f, "{file}:{line}:{column}: {kind}: {message} [{inspection}]")
    }
}

fn inspect_files(paths: &[PathBuf], engine: Engine, settings: &Settings) -> Result<Vec<Found>, String> {
    let mut found = Vec::new();
    for path in paths {
        if path.as_os_str() == "-" {
            let mut text = String::new();
            io::stdin().read_to_string(&mut text).map_err(|error| error.to_string())?;
            found.extend(problems("-", &text, engine, settings));
            continue;
        }
        let is_sql = |path: &PathBuf| path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("sql"));
        let files = match path.is_dir() {
            true => files_in(std::slice::from_ref(path), MAX_SIZE).filter(is_sql).collect(),
            false => vec![path.clone()],
        };
        for file in files {
            let (_, text) = SqlFile::open(file.clone()).map_err(|error| error.message)?;
            found.extend(problems(&file.display().to_string(), &text, engine, settings));
        }
    }
    Ok(found)
}

fn problems(file: &str, text: &str, engine: Engine, settings: &Settings) -> Vec<Found> {
    let problems = check(None, engine, text, false).into_iter();
    let shown = problems.filter(|problem| !settings.ignored_checks.contains(problem.check.id()));
    let found = shown.map(|problem| {
        let before = &text[..problem.range.start];
        let line = &before[before.rfind('\n').map_or(0, |end| end + 1)..];
        Found {
            file: file.to_owned(),
            line: before.matches('\n').count() + 1,
            column: line.chars().count() + 1,
            is_hint: problem.is_hint,
            inspection: problem.check.id(),
            message: problem.message,
        }
    });
    found.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(arguments: &[&str]) -> Result<Call, String> {
        read(arguments.iter().map(OsString::from))
    }

    #[test]
    fn a_terminal_opens_files_and_changes_data_sources() {
        let file = |name: &str| path::absolute(name).unwrap();
        let open = Wish::Open { files: vec![file("a.sql"), file("b.sql")], line: Some(12), waits: true };
        assert_eq!(call(&["--wait", "a.sql", "--line=12", "b.sql"]), Ok(Call::Start(open)));

        let database =
            DataSource { database: file("shop.db").display().to_string(), ..DataSource::new(Engine::Sqlite) };
        let add = SourceChange::Add { name: Some("shop".into()), url: database.url() };
        assert_eq!(call(&["sources", "add", "--name", "shop", "sqlite:shop.db"]), Ok(Call::Change(add)));
        let change = SourceChange::Change { source: "shop".into(), name: Some("old shop".into()), url: None };
        assert_eq!(call(&["sources", "change", "shop", "--name", "old shop"]), Ok(Call::Change(change)));
    }

    #[test]
    fn a_terminal_merges_with_and_without_a_base() {
        let file = |name: &str| path::absolute(name).unwrap();
        let versions = |base| Versions { sides: [file("a.sql"), file("b.sql")], base, output: file("c.sql") };
        assert_eq!(call(&["merge", "a.sql", "b.sql", "c.sql"]), Ok(Call::Merge(versions(None))));
        let merge = call(&["merge", "a.sql", "b.sql", "base.sql", "c.sql"]);
        assert_eq!(merge, Ok(Call::Merge(versions(Some(file("base.sql"))))));
    }

    #[test]
    fn the_sql_files_of_a_folder_are_inspected() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.sql"), "SELECT 1;\nDELETE FROM orders;").unwrap();
        std::fs::write(folder.path().join("b.sql"), "SELECT '가', id FROM orders WHERE id = NULL;").unwrap();
        std::fs::write(folder.path().join("notes.txt"), "DELETE FROM orders").unwrap();
        let mut settings = Settings::default();
        let paths = [folder.path().to_path_buf()];
        let places = |settings: &Settings| {
            let found = inspect_files(&paths, Engine::Mysql, settings).unwrap();
            found.into_iter().map(|found| (found.inspection, found.line, found.column)).collect::<Vec<_>>()
        };
        assert_eq!(places(&settings), [("every-row", 2, 1), ("null-comparison", 1, 37)]);
        settings.ignored_checks.insert("every-row".into());
        assert_eq!(places(&settings), [("null-comparison", 1, 37)]);
    }

    #[test]
    fn files_are_formatted_in_place() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("report.sql");
        std::fs::write(&path, "\u{feff}select id from orders\r\nwhere id=1;\r\n").unwrap();
        format_files(std::slice::from_ref(&path), Engine::Mysql, Style::default()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "\u{feff}SELECT id\r\nFROM orders\r\nWHERE id = 1;\r\n");
    }
}
