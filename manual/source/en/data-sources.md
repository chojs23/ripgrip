# Data sources

A data source is a saved connection to a database.

![The window with all data sources, on the page General](source-general)

## Add a data source
menu: File > Data Sources
key: sources

Click **+** and choose the database type. If you have a connection URL, paste it into **URL**, and ripgrip fills in the
other fields. JDBC URLs and `mongodb+srv` URLs also work.

ripgrip saves passwords in the system keychain: Keychain on macOS, Credential Manager on Windows, GNOME Keyring or KWallet on Linux. If you clear **Save passwords in the system keychain**, ripgrip asks for the password after each start.

You can give each data source a color. Everything that belongs to the data source shows this color. You can use red for production databases, for example.

## SSH and TLS #ssh

If you can only reach the database through another server, enter that server in **SSH server**. ripgrip uses the same keys,
agent and `~/.ssh/config` as the `ssh` command. The server must be in your known hosts. If it is not, connect to it once
with `ssh` in a terminal.

![The page SSH/TLS](source-ssh)

If you leave the SSH port or the local port empty, ripgrip chooses one.

Under **TLS**, choose the encryption mode and whether ripgrip checks the certificate of the server. You can also set a CA certificate, a client certificate and a client key. ripgrip does not support keys with a passphrase.

## Options

The options apply to one data source.

![The page Options](source-options)

| Option | Description |
| --- | --- |
| **Read-only** | Blocks all statements that change data or structure |
| **Ask before changes** | Shows each change and runs it after you confirm |
| **Transactions** | Whether ripgrip commits each statement or you commit yourself |
| **Connect timeout** | How long to wait for a server that does not respond |
| **Time limit** | Stops queries that take longer. Exports and imports have no limit |
| **Keep alive** | Sends a query at regular intervals so that firewalls do not close the connection |
| **Auto-disconnect** | Closes the connection after the set time without use |
| **Time zone** | The time zone for displaying times |
| **Startup SQL** | SQL that runs at the start of each session, for example `SET ROLE reader` |

: Read-only prevents accidental changes. To block all changes, use a database user without write permission. ripgrip saves startup SQL without encryption, so do not enter passwords in it.

## Several databases on one server

You need only one data source for a PostgreSQL or SQL Server server with several databases. Choose the databases to show
[in the explorer](explorer#choose-schemas).

## Query several data sources #joined
where: + > Several Data Sources
for: SQL databases, read-only

This type of data source reads from other data sources, so one query can use tables from all of them.

```sql
> SELECT c.name, l.level
> FROM shop.customers c
>   JOIN crm.levels l ON l.customer = c.id;|>
```

![A joined data source named all, and a query over two databases](joined)

Write the name of the data source before the name of the table. If a MySQL data source has no database set, write
`crm.db.table`.

: The server of a table evaluates the conditions on that table alone. ripgrip loads up to 2,000,000 rows from each table and converts decimals to floating-point numbers.

## Databases in AWS #aws
where: + > Find in AWS Account

Choose an AWS profile and the regions to search. ripgrip lists the RDS, Aurora, ElastiCache and DynamoDB databases it
finds and adds the ones you tick. AWS does not provide passwords or SSH servers, so you have to enter them yourself.

## Folders and order

You can create folders with the **+** button of the explorer. Drag a data source into a folder, or drag it up or down to
change the order.

To share a data source, select it and press {=secondary-c}. The other person can paste the copied text into their
explorer. The text does not contain the password.
