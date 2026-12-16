# ripdatagrip

A fast, native database tool in the style of DataGrip, written in Rust with
[GPUI](https://gpui-kit.com), the interface library of the Zed editor. It works with
PostgreSQL, MySQL/MariaDB and SQLite, also through an SSH tunnel.

![A query console with its result](docs/images/console.png)

![Table data with changes that are not submitted yet](docs/images/edits.png)

![A new column, with the SQL that adds it](docs/images/modify-table.png)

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
`~/Library/Application Support/ripdatagrip`). Passwords are never written there.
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

## Documentation

- [Features](docs/features.md): what DataGrip does, and what this app has so far
- [Architecture](docs/architecture.md): how the code is organised, and why
- [Roadmap](docs/roadmap.md): what comes next, and the known limits
- [Third-party material](THIRD_PARTY.md)

This project is not connected to JetBrains. DataGrip and IntelliJ are
trademarks of JetBrains s.r.o.
