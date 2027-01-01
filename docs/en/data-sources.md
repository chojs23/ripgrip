# Data sources

A data source contains the details that are required to connect to a database, such as the address, the user and the connection options. Before you can work with a database, you need to add a data source for it.

![The window with all data sources, on the page General](source-general)

## Add a data source
menu: File > Data Sources
key: sources

1. Click **+** and select the database type.
2. Enter the connection details. If you paste a connection URL into **URL**, the other fields are filled in automatically. JDBC URLs and `mongodb+srv` URLs are also supported.
3. Click **Test Connection** to check the connection, and then click **OK**.

To connect through a Unix socket, enter its path in **Host**, for example `/tmp` for PostgreSQL or `/tmp/mysql.sock` for MySQL.

Passwords are stored in the keychain of the operating system: Keychain on macOS, Credential Manager on Windows, and GNOME Keyring or KWallet on Linux. If you clear **Save passwords in the system keychain**, you have to enter the password each time you start ripgrip.

If no password is saved for a PostgreSQL, CockroachDB or Redshift data source, the password in `~/.pgpass` is used.

You can assign a color to each data source. The color is displayed on everything that belongs to the data source.

## SSH and TLS #ssh

If the database is only accessible through another server, enter that server in **SSH server**. The keys, the agent and the `~/.ssh/config` file of the `ssh` command are used for the connection. If you leave the SSH port or the local port empty, the port is selected automatically.

![The page SSH/TLS](source-ssh)

When you connect to an SSH server for the first time, the fingerprint of its key is displayed. Check the fingerprint and click **Connect**. The key is then saved in `~/.ssh/known_hosts`.

In **TLS**, select the encryption mode and whether to verify the server certificate. If required, specify a CA certificate, a client certificate and a client key. Client keys with a passphrase are not supported.

## Options

On the Options page, you can configure the following settings for each data source.

![The page Options](source-options)

| Option | Description |
| --- | --- |
| **Read-only** | Blocks all statements that change data or structure |
| **Ask before changes** | Displays statements that change something and asks for confirmation before running them |
| **Transactions** | Specifies whether each statement is committed automatically or you commit manually |
| **Isolation Level** | The isolation level for new sessions |
| **Connect timeout** | The time to wait for a server that does not respond |
| **Structure** | Specifies when columns and indexes are loaded. With **Names first**, they are loaded when a table is used. **Automatic** does this for databases with more than 5,000 tables or 500 MongoDB collections |
| **Databases**, **Schemas** | The names to load, for example `app_*, public`. `-*_old` excludes names |
| **Time limit** | Queries that take longer are stopped. The limit does not apply to exports and imports |
| **Keep alive** | Sends a query at regular intervals so that firewalls do not close the connection |
| **Auto-disconnect** | Closes connections that have not been used for this time |
| **Time zone** | The time zone in which times are displayed |
| **Startup SQL** | SQL that runs at the start of each session, for example `SET ROLE reader` |

: To rule out changes completely, connect as a database user without write permission. The startup SQL is stored without encryption, so do not enter passwords in it.

## Several databases on one server

If a PostgreSQL or SQL Server server has several databases, you only need to add one data source. You can [select the databases](explorer#choose-schemas) to show in the explorer.

## Query several data sources #joined
where: + > Several Data Sources
for: SQL databases, read-only

You can query tables from different data sources in a single query. Click **+**, select **Several Data Sources** and add the data sources. Then run your query in a console of the new data source.

```sql
> SELECT c.name, l.level
> FROM shop.customers c
>   JOIN crm.levels l ON l.customer = c.id;|>
```

![A joined data source named all, and a query over two databases](joined)

Enter the name of the data source before the table name. If no database is specified for a MySQL data source, add the name of the database as well, for example `crm.db.table`.

: Conditions that apply to a single table are processed by the server of that table. Up to 2,000,000 rows are read from each table, and decimals are converted to floating-point numbers.

## SQL files as a data source #sql-files
where: + > DDL Data Source
for: SQL databases

You can view the tables that SQL files create, such as the migration files of a project, without a database.

1. Click **+**, select **DDL Data Source** and select the type of database that the files are written for.
2. Click **Add Folder…** or **Add Files…** and select the SQL files.

![A table from migration files, and the statement that creates it](ddl-data-source)

Double-click a table to open the file at the statement that creates it. The explorer is updated when a file is changed.

To save a schema of a database as SQL files, right-click the schema and select **Dump to DDL Data Source…**. You can later [compare](compare#structure) the schema with the files and update the files.

: Files are read in the order of their names, for example `V2` before `V10`. Files larger than 20 MB are skipped.

## Databases in AWS #aws
where: + > Find in AWS Account

You can search your AWS account for RDS, Aurora, ElastiCache and DynamoDB databases and add them as data sources.

1. Select an AWS profile and the regions to search.
2. In the list, select the databases to add.

Enter the passwords and SSH servers manually.

## Import connections #import
where: + > Import Connections

You can import the connections of DBeaver and TablePlus, and the databases in a Docker Compose file.

1. Click **+** and select **Import Connections…**. The connections of DBeaver and TablePlus on this computer are listed.
2. To import from a file, click **Choose a File…** and select `data-sources.json` of DBeaver, `Connections.plist` of TablePlus or a Docker Compose file.
3. Select the connections to import, and then click **Import**.

![Connections from DBeaver and a Docker Compose file](import-connections)

Passwords are imported from DBeaver and Docker Compose. For connections of TablePlus, enter the passwords manually.

## Disconnect
where: Right-click a data source > Disconnect
key: explorer.disconnect

Connected data sources are marked with a green dot in the explorer. You can close all connections of a data source. Open transactions are rolled back.

## Folders and order

You can organize data sources in folders. Click the **+** button in the explorer to create a folder, and then drag data sources into it. To change the order, drag a data source up or down.

To share the settings of a data source with someone else, select the data source and press {=secondary-c}. When the other person pastes the copied text into their explorer, the same data source is added. The password is not copied.
