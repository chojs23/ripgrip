//! All tests of this crate that see it from outside, in one program: each program of its own would
//! link every library again, which takes longer than running most of them.

mod changing;
mod chart;
mod clickhouse;
mod cloud;
mod code;
mod connections;
mod ddl_files;
mod debugger;
mod diagram;
mod duckdb;
mod dynamodb;
mod engines;
mod find;
mod joined;
mod mongodb;
mod oracle;
mod patience;
mod proxy;
mod redis;
mod redshift;
mod release;
mod risks;
mod source_folders;
mod update;
mod virtual_keys;
