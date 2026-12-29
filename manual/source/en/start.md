# First steps
From an empty window to your first result.

## Install

| System | File | |
| --- | --- | --- |
| macOS | `.dmg` | Open it and drag ripgrip to Applications |
| Windows | `setup.exe` | Run it |
| Linux | `.deb` or `.AppImage` | Install the package, or make the AppImage executable and start it |

With [rustup](https://rustup.rs) on your computer, you can also build it yourself:

```
cargo run --release
```

## Connect to a database
menu: File > Data Sources
key: sources

1. Click **New Data Source**.
2. Choose the database type. Fill in the host, user and password, or paste a whole URL.
3. Click **Test Connection**. It shows the version of the server, or says what went wrong.
4. Click **OK**.

A SQLite file needs no data source first. Drop it on the window, or open it with ripgrip.

: [Data sources](data-sources) explains SSH, TLS and all other options.

## Look at a table

Open the data source in the explorer on the left and double-click a table. Click a column name to sort, and a cell to
select it. Double-click a cell to change it. Nothing is written until you [submit](editing#submit).

## Run a query
menu: Run > Execute or Submit
key: run

Press {console.new} for a console, type a query and press {run}.

```sql
> SELECT city, count(*)
> FROM customers
> GROUP BY city;|>

SELECT * FROM orders;
```

The green frame shows what will run: the statement at the caret. The result opens below.

## Find anything
key: go-to commands

{go-to} finds tables, columns, consoles and files by a part of their name. {commands} finds commands and settings, with
their shortcuts.
