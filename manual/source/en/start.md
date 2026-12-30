# Getting started

## Install

| System | File | |
| --- | --- | --- |
| macOS | `.dmg` | Open the file and drag ripgrip to the Applications folder |
| Windows | `setup.exe` | Run the installer |
| Linux | `.deb` or `.AppImage` | Install the package, or make the AppImage executable and run it |

To build ripgrip yourself, install [rustup](https://rustup.rs) and run this command in the source folder:

```
cargo run --release
```

## Connect to a database
menu: File > Data Sources
key: sources

1. Click **New Data Source**.
2. Choose the database type and enter the host, user and password. You can also paste a connection URL.
3. Click **Test Connection**. ripgrip shows the server version, or the error if the connection fails.
4. Click **OK**.

To open a SQLite file, drag it onto the window or open it with ripgrip. You don't have to add a data source first.

: For SSH, TLS and the other options, see [Data sources](data-sources).

## Open a table

Expand the data source in the explorer and double-click a table. Click a column name to sort the rows by that column.
Double-click a cell to edit it. ripgrip saves edits in the database when you [submit](editing#submit) them.

## Run a query
menu: Run > Execute or Submit
key: run

Press {console.new} to open a console, type a query and press {run}. The statement at the caret runs, and its result
opens below the console.

![A console with a query and its result](overview)

## Find a table or command
key: go-to commands

Press {go-to} and type part of a name to find a table, column, console or file. Press {commands} to find a command or a
setting.
