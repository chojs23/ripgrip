# Getting started

## Install

| System | File | |
| --- | --- | --- |
| macOS | `.dmg` | Open the file and drag ripgrip to the Applications folder |
| Windows | `setup.exe` | Run the installer |
| Linux | `.deb` or `.AppImage` | Install the package, or make the AppImage executable and run it |

To build ripgrip from source, install [rustup](https://rustup.rs) and run the following command in the source folder:

```
cargo run --release
```

## Connect to a database
menu: File > Data Sources
key: sources

To connect to a database, add its connection details as a data source.

1. Click **New Data Source**.
2. Select the database type.
3. Enter the host, user and password. If you have a connection URL, you can paste it into **URL** instead.
4. Click **Test Connection**. If the connection works, the server version is displayed. Otherwise, you see the error message.
5. Click **OK**.

You can open SQLite files without adding a data source. Drag the file onto the window, or open it with ripgrip.

: For SSH, TLS and other connection options, see [Data sources](data-sources).

## Open a table

Expand the data source in the explorer and double-click a table to view its data.

- To sort the data, click a column name.
- To edit a value, double-click the cell. Your changes are saved in the database when you [submit](editing#submit) them.

## Run a query
menu: Run > Execute or Submit
key: run

1. Press {console.new} to open a console.
2. Enter a query.
3. Press {run}.

The query at the caret runs, and the result is displayed below the console.

![A console with a query and its result](overview)

## Find a table or command
key: go-to commands

Press {go-to} and type part of a name to find a table, column, console or file. To find a command or a setting, press
{commands}.
