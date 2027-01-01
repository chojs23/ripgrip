# Getting started

## Install

| System | Download | |
| --- | --- | --- |
| macOS | [Apple silicon](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-macos-arm64.dmg), [Intel](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-macos-x86_64.dmg) | Open the file and drag ripgrip to the Applications folder |
| Windows | [.exe](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-windows-x64-setup.exe), [.zip](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-windows-x64.zip) | Run the installer, or unpack the .zip file and run `ripgrip.exe` |
| Linux | [.deb](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-linux-x86_64.deb), [.AppImage](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-linux-x86_64.AppImage) | Install the package, or make the AppImage executable and run it |

On macOS, you can also install ripgrip with [Homebrew](https://brew.sh):

```
brew install --cask chojs23/tap/ripgrip
```

ripgrip is not notarized by Apple. Homebrew removes the quarantine attribute from the app, so the security warning below is not displayed.

The first time you open ripgrip, macOS and Windows display a security warning. To open it:

- macOS: Go to System Settings > Privacy & Security and click “Open Anyway”.
- Windows: Click “More info”, and then click “Run anyway”.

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
4. Click **Test Connection**.
5. Click **OK**.

You can open SQLite and DuckDB files without adding a data source. Drag the file onto the window, or open it with ripgrip.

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
