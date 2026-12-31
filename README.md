# ripgrip

Fast, lightweight, feature-rich client for SQL and NoSQL databases, written in
Rust with [GPUI](https://gpui-kit.com). It runs on macOS, Windows and Linux.

[Download](https://ripgrip.dev) · [Manual](https://ripgrip.dev/manual/)

![A query console with its result](.github/images/console.webp)

|                                                                                                                                     |                                                                                                               |
| ----------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| ![Rows that are changed, deleted and added, but not submitted yet](.github/images/edits.webp)<br>Changes wait until you submit them | ![A new column, with the SQL that adds it](.github/images/modify-table.webp)<br>A new column, with its SQL    |
| ![Sales by week as a line for each status](.github/images/chart.webp)<br>A table as a chart                                         | ![The keys of a Redis database, and the fields of one](.github/images/redis.webp)<br>Keys and values of Redis |

## Databases

- PostgreSQL
- CockroachDB
- Amazon Redshift
- MySQL and MariaDB
- SQLite
- SQL Server
- MongoDB
- Redis
- DynamoDB

## Performance

The same table opened in DataGrip and in ripgrip, on the same Mac:

|                                                      | DataGrip 2026.3.2 | ripgrip 0.1.0 |
| ---------------------------------------------------- | ----------------: | ------------: |
| Download                                             |          1,283 MB |         41 MB |
| Installed size                                       |            3.3 GB |         86 MB |
| Initialize                                           |             2.0 s |        0.16 s |
| Memory after the start                               |          1,169 MB |         79 MB |
| Memory with a table open, 500 rows                   |          1,556 MB |         93 MB |
| Memory with a table open, 100,000 rows               |          1,776 MB |        170 MB |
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
