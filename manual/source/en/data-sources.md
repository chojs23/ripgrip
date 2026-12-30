# Data sources

A data source is a saved connection to a database.

![The window with all data sources, on the page General](source-general)

## Add a data source
menu: File > Data Sources
key: sources

Click **+** and choose the database type. If you have a connection URL, paste it into **URL**, and ripgrip fills in the
other fields. JDBC URLs and `mongodb+srv` URLs also work.

Passwords are saved in the system keychain. This is Keychain on macOS, Credential Manager on Windows, and GNOME Keyring or
KWallet on Linux. If you clear **Save passwords in the system keychain**, ripgrip asks for the password after each start.

You can give each data source a color. It is shown on everything that belongs to the data source, so you can use red for
production databases, for example.

## SSH and TLS #ssh

If you can only reach the database through another server, enter that server in **SSH server**. ripgrip uses the same keys,
agent and `~/.ssh/config` as the `ssh` command. The server must be in your known hosts. If it is not, connect to it once
with `ssh` in a terminal.

![The page SSH/TLS](source-ssh)

If you leave the SSH port and the local port empty, they are chosen automatically.

**TLS** sets the encryption mode and whether the certificate of the server is checked. You can also set a CA certificate, a
client certificate and a client key. Keys with a passphrase are not supported.

## Options

The options apply to one data source.

![The page Options](source-options)

| Option | Description |
| --- | --- |
| **Read-only** | Blocks all statements that change data or structure |
| **Ask before changes** | Shows each change and runs it after you confirm |
| **Transactions** | Whether statements are committed automatically or by you |
| **Connect timeout** | How long to wait for a server that does not respond |
| **Time limit** | Stops queries that take longer. Exports and imports are not limited |
| **Keep alive** | Sends a query at regular intervals so that firewalls do not close the connection |
| **Auto-disconnect** | Closes the connection when it has not been used for the set time |
| **Time zone** | The time zone in which times are shown |
| **Startup SQL** | SQL that runs at the start of each session, for example `SET ROLE reader` |

: Read-only prevents accidental changes. To block changes completely, use a database user without write permission. Startup
SQL is saved without encryption, so do not enter passwords in it.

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

Write the name of the data source before the name of the table. If no database is set for a MySQL data source, write
`crm.db.table`.

: Conditions on a single table are evaluated on its server. Up to 2,000,000 rows are loaded from each table. Decimals are
converted to floating-point numbers.

## Databases in AWS #aws
where: + > Find in AWS Account

Choose an AWS profile and the regions to search. ripgrip lists the RDS, Aurora, ElastiCache and DynamoDB databases it
finds and adds the ones you tick. AWS does not provide passwords or SSH servers, so you have to enter them yourself.

## Folders and order

You can create folders with the **+** button of the explorer. Drag a data source into a folder, or drag it up or down to
change the order.

To share a data source, select it and press {=secondary-c}. The other person can paste the copied text into their
explorer. The text does not contain the password.
