# ripgrip

Fast, lightweight, feature-rich client for SQL and NoSQL databases, written in
Rust with [GPUI](https://gpui-kit.com). It runs on macOS, Windows and Linux.

[Download](https://ripgrip.dev) · [Manual](https://ripgrip.dev/manual/)

![A query is completed and run, and its 100,000 rows are scrolled to the end](.github/images/film.webp)

|                                                                                               |                                                                                   |
| --------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| ![Rows that are changed, deleted and added, but not submitted yet](.github/images/edits.webp) | ![A new column, with the SQL that adds it](.github/images/modify-table.webp)      |
| ![Sales by week as a line for each status](.github/images/chart.webp)                         | ![The keys of a Redis database, and the fields of one](.github/images/redis.webp) |

## Databases

- PostgreSQL
- CockroachDB
- Amazon Redshift
- MySQL and MariaDB
- SQLite
- DuckDB
- ClickHouse
- SQL Server
- Oracle
- MongoDB
- Redis
- DynamoDB

## Performance

The same table opened in DataGrip and in ripgrip, on the same Mac:

|                                                      | DataGrip 2026.3.2 | ripgrip 0.1.2 |
| ---------------------------------------------------- | ----------------: | ------------: |
| Download                                             |          1,283 MB |         63 MB |
| Installed size                                       |            3.3 GB |        140 MB |
| Initialize                                           |             2.0 s |        0.16 s |
| Memory after the start                               |          1,169 MB |         78 MB |
| Memory with a table open, 500 rows                   |          1,556 MB |         92 MB |
| Memory with a table open, 100,000 rows               |          1,776 MB |        168 MB |
| CPU idle                                             |         about 2 % |   below 0.1 % |
| Read 500 rows                                        |              1 ms |          1 ms |
| Read 100,000 rows (8 MB), first time after the start |             1.1 s |        0.03 s |

## Run

```sh
cargo run --release
```

This needs [rustup](https://rustup.rs), which installs the Rust version from
`rust-toolchain.toml` by itself.

## Test

```sh
cargo test --workspace                        # SQL, SQLite and the user interface
docker compose up -d --wait                   # throwaway servers of every database
cargo test --workspace -- --include-ignored   # everything
docker compose down -v
```

The user interface tests click through the real app without opening a window. To
see what they see:

```sh
RIPGRIP_SCREENSHOTS=/tmp/shots cargo test -p ripgrip-app
```

## License

[Apache-2.0](LICENSE). Fonts, icons and libraries of others have their own, see
[third-party material](THIRD_PARTY.md).

This project is not connected to JetBrains. DataGrip and IntelliJ are
trademarks of JetBrains s.r.o.
