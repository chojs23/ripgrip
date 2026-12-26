# ripgrip

A fast, native database tool in the style of DataGrip, written in Rust with
[GPUI](https://gpui-kit.com), the interface library of the Zed editor. It runs on
macOS, Windows and Linux, and works with PostgreSQL, MySQL/MariaDB, SQLite, Redis
and DynamoDB. Servers can be reached through an SSH tunnel, except DynamoDB.

![A query console with its result](.github/images/console.png)

- **Write SQL** with completion, checks, quick fixes, formatting and query plans.
- **Change data** in a grid, and submit all changes together after a look at the SQL.
- **Change tables** in a dialog that shows the SQL first.
- **See results** as a grid, a chart or a map.
- **Move data**: import CSV and Excel files, export as CSV, Excel, JSON, SQL and more,
  or copy a table straight into another database.
- **Browse Redis** keys and **DynamoDB** items, and change them.

| | |
| --- | --- |
| ![Rows that are changed, deleted and added, but not submitted yet](.github/images/edits.png)<br>Changes wait until you submit them | ![A new column, with the SQL that adds it](.github/images/modify-table.png)<br>A new column, with its SQL |
| ![Sales by week as a line for each status](.github/images/chart.png)<br>A table as a chart | ![The keys of a Redis database, and the fields of one](.github/images/redis.png)<br>Keys and values of Redis |

## Performance

The same table opened in DataGrip and in ripgrip, on the same Mac:

| | DataGrip 2026.3.2 | ripgrip 0.1.0 |
| --- | ---: | ---: |
| Download | 1,283 MB | 29 MB |
| Installed size | 3.3 GB | 64 MB |
| Start until the main window is there | 2.0 s | 0.13 s |
| Memory after the start | 1,169 MB | 77 MB |
| Memory with a table open, 500 rows | 1,556 MB | 90 MB |
| Memory with a table open, 100,000 rows | 1,776 MB | 166 MB |
| CPU while nothing happens, of one core | about 2 % | below 0.1 % |
| Read 500 rows | 1 ms | 1 ms |
| Read 100,000 rows (8 MB), first time after the start | 1.1 s | 0.03 s |

How this was measured, in December 2026:

- An Apple M5 Max with 48 GB and macOS 26.7, and MySQL 8.4 in
  Docker on the same machine.
- Both apps had new settings, no plugins but the bundled ones, the same window
  size, and their window in front. They took turns, and each number is the middle
  one of three runs or more.
- Both apps had been started before, so their files were already in the cache of
  the system. The first start after a reboot was not measured.
- The time to read rows is from the query to the last byte, seen between the app
  and the server. It does not include drawing. DataGrip gets faster when it reads
  the same rows again: 0.6 to 0.7 s.
- Typing and scrolling were not compared.

DataGrip also does more. It knows many more databases, and comes with Git,
plugins and AI tools, so it has more to load.

## Run

```sh
cargo run --release
```

This needs [rustup](https://rustup.rs), which installs the Rust version from
`rust-toolchain.toml` by itself.

Click **+** in the Database Explorer, choose a database type and fill in the
connection. Double-click a table to see its data, or press `Cmd+Shift+L` for a
query console.

Settings and consoles are kept in the system's settings folder (on macOS
`~/Library/Application Support/ripgrip`). Passwords are never written there.
They go to the system keychain, or stay in memory if you turn that off.

## Shortcuts

On Windows and Linux, use `Ctrl` in place of `Cmd`.

| Where | Keys | Action |
| --- | --- | --- |
| Everywhere | `Cmd+Shift+L` | New query console |
| | `Cmd+O` | Open an SQL file |
| | `Cmd+S`, `Cmd+Shift+S` | Save the file, or save the SQL as a new one |
| | `Cmd+W` | Close the tab |
| | `Cmd+1` | Go to the Database Explorer, or hide it when you are there |
| | `Shift+F10` | Open the menu of the selected object or cell |
| Database Explorer | `Enter`, `F4` | Open the data of a table |
| | `Cmd+B` | Show the SQL that creates the object |
| | `Cmd+F6` | Change the columns, indexes and keys of a table. The SQL is shown first |
| | `Shift+F6`, `Cmd+Backspace` | Rename or drop it. The SQL is shown first |
| Console | `Cmd+Enter` | Run the statement at the caret, or the selection |
| | `Cmd+Shift+E` | Explain the plan of the statement |
| | `Cmd+Alt+L` | Format the selected statements, or all |
| | `Cmd+/` | Comment lines out, or in again |
| | `Cmd+Alt+E` | Put a statement from the history into the console |
| | `Ctrl+Space` | Complete |
| | `Cmd+B`, or `Cmd` and a click | Go to the declaration of a name |
| | `F4` | Open the data of the table at the caret |
| | `Cmd+F` | Find and replace |
| Table data and query results | `Enter`, `F2`, or just type | Edit the cell |
| | `Cmd+Alt+N`, `Cmd+Alt+D` | Set NULL, or the default of the column |
| | `Cmd+D` | Clone the row |
| | `Cmd+Backspace` | Delete the selected rows |
| | `F4`, `Cmd+B` | Go to the row that a foreign key refers to |
| | `Cmd+Enter` | Submit all changes |
| | `Cmd+R` | Reload (table data and DDL) |

## Test

```sh
cargo test --workspace                        # SQL, SQLite and the user interface
docker compose up -d --wait                   # throwaway PostgreSQL, MySQL, MariaDB and SSH servers
cargo test --workspace -- --include-ignored   # everything
docker compose down -v
```

The user interface tests click through the real app without opening a window. To
see what they see:

```sh
RDG_SCREENSHOTS=/tmp/shots cargo test -p rdg-app
```

## License

[Apache-2.0](LICENSE). Fonts, icons and libraries of others have their own, see
[third-party material](THIRD_PARTY.md).

This project is not connected to JetBrains. DataGrip and IntelliJ are
trademarks of JetBrains s.r.o.
