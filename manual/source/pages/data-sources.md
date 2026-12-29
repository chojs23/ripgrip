# Data sources
A data source is a saved connection: where the database is, who you are, and how careful ripgrip should be with it.

![The window with all data sources, on the page General](source-general)

## Add one
menu: File > Data Sources
key: sources

Click **+** and choose the database type. If you have a URL, paste it into **URL**, and the other fields fill in by
themselves. JDBC URLs and `mongodb+srv` work too.

Passwords go to the keychain of your system: Keychain on macOS, Credential Manager on Windows, GNOME Keyring or KWallet on
Linux. Without the tick at **Save passwords in the system keychain**, ripgrip asks again after each start.

The color marks everything that belongs to the data source. Red for production is a good habit.

## SSH and TLS #ssh

Fill in **SSH server** if you reach the database only through another machine. ripgrip uses the keys, the agent and the
settings that your `ssh` command uses, `~/.ssh/config` included. The server has to be a known host already, so connect once
with `ssh` in a terminal.

![The page SSH/TLS](source-ssh)

The SSH port and the local port are chosen automatically, unless you fill them in.

**TLS** sets how the connection is encrypted and whether the certificate is checked. You can give your own CA certificate, a
client certificate and its key. Keys with a passphrase don't work here.

## Options

These belong to one data source. All of them can stay as they are.

![The page Options](source-options)

| Option | What it does |
| --- | --- |
| **Read-only** | Refuses everything that changes data or structure |
| **Ask before changes** | Shows each change and waits for your answer |
| **Transactions** | Commits each statement by itself, or waits for you |
| **Connect timeout** | How long to wait for a server that doesn't answer |
| **Time limit** | Stops queries that take longer. Exports and imports have no limit |
| **Keep alive** | Sends a small query now and then, so that a firewall doesn't cut the connection |
| **Auto-disconnect** | Closes connections that you no longer use |
| **Time zone** | Shows times in another zone than that of the server |
| **Startup SQL** | Runs at the start of every session, for example `SET ROLE reader` |

: Read-only protects you from mistakes. Against intent, use a database user without write permissions. Startup SQL is
saved as plain text, so don't put a password into it.

## Several databases of one server

PostgreSQL, SQL Server and others keep many databases on one server. Leave **Database** as it is, and choose
in the explorer [which ones you want to see](explorer#choose-schemas).

## Query several data sources at once #joined
where: + > Several Data Sources
for: SQL databases, only for reading

A joined data source has no server of its own. It lets one query read from several others:

```sql
> SELECT c.name, l.level
> FROM shop.customers c
>   JOIN crm.levels l ON l.customer = c.id;|>
```

![A joined data source named all, and a query over two databases](joined)

The name of the data source comes first, then the table. If a MySQL source has no database, write `crm.db.table`.

: Conditions on a single table are checked on its own server. Up to 2,000,000 rows of each table are fetched. Decimals
become floating-point numbers on the way.

## Databases in AWS #aws
where: + > Find in AWS Account

Choose a profile of your AWS settings and the regions to look at. ripgrip lists the databases of RDS, Aurora, ElastiCache
and DynamoDB, and adds those that you tick. AWS doesn't tell passwords or SSH servers, so fill these in yourself.

## Folders and order

The **+** of the explorer also makes folders. Drag data sources into them, or up and down. To hand a data source
to somebody else, copy it with {=secondary-c} and paste the text into their explorer. The password is not in it.
