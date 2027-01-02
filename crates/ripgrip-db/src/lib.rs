//! Everything the app does with a database, without any UI.
//!
//! - [`DataSource`] and [`Store`]: what to connect to, and where that is saved
//! - [`Session`]: one open connection that runs statements
//! - [`Catalog`]: the introspected schemas, tables and columns
//! - [`structure`]: a whole schema as SQL
//! - [`client_tools`]: runs `pg_dump` and its like
//! - [`edit`], [`change`], [`design`], [`template`], [`export`], [`import`], [`guess`], [`copy`], [`copy_result`], [`compare`], [`compare_rows`], [`compare_results`],
//!   [`chart`], [`diagram`], [`code`], [`complete`], [`find`] and [`navigate`]: features built on top of those
//! - [`cloud`]: finds the databases of an AWS account
//! - [`connections`]: reads those of other tools
//! - [`choices`]: what can stand in a column, to pick from
//! - [`map`]: rows as points, lines and areas
//! - [`joined`]: one query over the tables of several data sources
//! - [`generate`]: fills a table with made-up rows
//! - [`related`]: rows together with those of other tables that belong to them
//! - [`summary`]: what the values of a column are like
//! - [`undo`]: keeps the rows that statements change, and puts them back
//! - [`grants`] and [`roles`]: who there is, and who may do what
//! - [`text_search`]: finds and replaces in many files
//! - [`text_diff`]: compares two texts
//! - [`shell`]: the statements and values of MongoDB
//! - [`svg`]: what the pictures of diagrams and charts share
//! - [`keys`]: what there is in Redis, which has none of the above

mod affected;
mod askpass;
mod aws;
mod bookmarks;
mod calendar;
mod catalog;
pub mod cell_file;
pub mod change;
pub mod channels;
pub mod chart;
pub mod checkup;
pub mod choices;
mod clickhouse;
pub mod client_tools;
pub mod cloud;
mod cluster;
pub mod code;
pub mod comments;
pub mod compare;
pub mod compare_results;
pub mod compare_rows;
mod compare_tables;
pub mod complete;
pub mod condition;
pub mod connections;
pub mod copy;
pub mod copy_result;
pub mod csv;
mod csv_style;
pub mod csv_table;
pub mod data_search;
mod ddl;
pub mod ddl_files;
pub mod debugger;
pub mod design;
pub mod diagram;
mod display;
pub mod document;
pub mod documents;
pub mod dump;
pub mod edit;
mod entra;
mod error;
mod excel;
pub mod export;
pub mod export_options;
pub mod export_tables;
mod file_sources;
pub mod find;
mod floats;
mod folders;
pub mod generate;
pub mod grants;
pub mod guess;
mod handover;
mod history;
pub mod import;
pub mod joined;
pub mod key_commands;
pub mod key_edit;
pub mod key_folders;
pub mod key_memory;
pub mod keys;
mod log_file;
pub mod map;
mod markup;
mod mcp;
mod mongo_options;
mod mssql_options;
mod name_pattern;
pub mod navigate;
mod oauth;
mod oracle;
mod others;
mod panels;
mod password_file;
mod plan;
pub mod portable;
mod proxy;
mod rebuild;
pub mod records;
pub mod redefine;
mod redshift;
pub mod related;
pub mod risks;
pub mod roles;
mod rounding;
pub mod script;
mod secrets;
mod session;
mod settings;
pub mod sheet;
pub mod shell;
mod source;
mod source_changes;
pub mod source_folders;
mod source_url;
mod sql_log;
pub mod status;
mod store;
pub mod stream_groups;
pub mod structure;
pub mod summary;
pub mod svg;
mod table_notes;
mod tabs;
pub mod template;
pub mod text_diff;
mod text_file;
pub mod text_merge;
pub mod text_search;
mod themes;
mod tls;
pub mod totals;
mod tunnel;
pub mod types;
pub mod undo;
mod unfinished;
pub mod update;
mod value;
mod versions;
mod virtual_objects;
mod ways;
mod web;
mod words;

pub use affected::Affected;
pub use askpass::answer_ssh;
pub use bookmarks::{Bookmark, MarkedLine, sort_bookmarks};
pub use catalog::{
    Catalog, Check, ColumnInfo, Deferral, Depth, ForeignKey, Index, IndexDetails, KeyRules, OnChange, Routine,
    RoutineKind, Schema, Table, TableKind, Wanted,
};
pub use csv_style::CsvStyle;
pub use ddl::{DbObject, ObjectKind, as_script};
pub use display::{Dates, Digits, Display, Nulls};
pub use error::{DbError, ErrorKind, Result};
pub use file_sources::{FileSources, Target};
pub use handover::{Asked, Caller, Versions, Wish, change_sources, has_to_start, wait_for_app};
pub use history::HistoryEntry;
pub use log_file::LogFile;
pub use mcp::McpAccess;
pub use mongo_options::{MongoLogin, MongoOptions, ReadsFrom};
pub use mssql_options::{MssqlLogin, MssqlOptions};
pub use name_pattern::NamePattern;
pub use oauth::forget_tokens;
pub use others::{Other, OtherKind};
pub use panels::{Panel, PanelLayout, Side};
pub use password_file::PasswordFile;
pub use plan::{Actual, Plan, Step};
pub use proxy::{Proxy, ProxyKind, ProxyLogin};
pub use secrets::{Credentials, MemorySecrets, Secret, SecretStore, keychain};
pub use session::{
    Canceller, Finish, Flow, Outcome, Reader, Session, Sink, Submitted, may_change, may_change_schema, one_statement,
};
pub use settings::{
    AfterClosing, CODE_SIZES, Completing, EditorLook, ExplorerLook, KeyPress, Keymap, Keys, Language, Look, Macro,
    NewVersions, Parameters, Qualify, RunScope, SavedScript, ScriptTarget, Settings, TabsPlace,
};
pub use source::{DataSource, Engine, Isolation, SourceColor, Times, TlsFiles, TlsMode};
pub use source_changes::{ListedSource, SourceChange, SourceStep};
pub use source_url::UrlExtras;
pub use sql_log::{Answer, LogEntry, LogStep, OnStep, SqlLog, exact_time, local_time, loggable};
pub use store::{Console, DATABASES, SchemaNames, ShownSchemas, Store, WindowState, Written};
pub use table_notes::{
    ColumnLayout, RowColor, RowColors, TableNote, TableNotes, UsedFilters, VirtualKeys, rename_notes,
};
pub use tabs::{SavedGroup, SavedLayout, SavedSplit, SavedTab, SavedTabs, SavedWindow, TabContent};
pub use text_file::{Charset, LineBreak, TextFormat, write_over};
pub use themes::{OwnTheme, ThemeId, ThemeMode, Themes};
pub use tunnel::{Ssh, Tunnels};
pub use value::{Collector, Column, Origin, ResultSet, Value, ValueKind, Window};
pub use versions::{Ended, Version};
pub use virtual_objects::{VirtualColumn, VirtualView, VirtualViews};
