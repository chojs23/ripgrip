# Data sources

A data source contains the details that are required to connect to a database, such as the address, the user and the connection options. Before you can work with a database, you need to add a data source for it.

![The window with all data sources, on the page General](source-general)

## Add a data source
menu: File > Data Sources
key: sources

1. Click **+** and select the database type.
2. Enter the connection details. If you paste a connection URL into **URL**, the other fields are filled in automatically. JDBC URLs and `mongodb+srv` URLs are also supported.
3. Click **Test Connection** to check the connection, and then click **OK**.

Passwords are stored in the keychain of the operating system: Keychain on macOS, Credential Manager on Windows, and GNOME Keyring or KWallet on Linux. If you clear **Save passwords in the system keychain**, you have to enter the password each time you start ripgrip.

You can assign a color to each data source. The color is displayed on everything that belongs to the data source. For example, you can use red for a production database to distinguish it from a test database.

## SSH and TLS #ssh

If the database is only accessible through another server, enter that server in **SSH server**. The keys, the agent and the `~/.ssh/config` file of the `ssh` command are used for the connection. If you leave the SSH port or the local port empty, the port is selected automatically.

![The page SSH/TLS](source-ssh)

You can only connect to an SSH server whose host key is known. If the host key is not known yet, connect to the server once with `ssh` in a terminal.

In **TLS**, select the encryption mode and whether to verify the server certificate. If required, specify a CA certificate, a client certificate and a client key. Client keys with a passphrase are not supported.

## Options

On the Options page, you can configure the following settings for each data source.

![The page Options](source-options)

| Option | Description |
| --- | --- |
| **Read-only** | Blocks all statements that change data or structure |
| **Ask before changes** | Displays statements that change something and asks for confirmation before running them |
| **Transactions** | Specifies whether each statement is committed automatically or you commit manually |
| **Connect timeout** | The time to wait for a server that does not respond |
| **Time limit** | Queries that take longer are stopped. The limit does not apply to exports and imports |
| **Keep alive** | Sends a query at regular intervals so that firewalls do not close the connection |
| **Auto-disconnect** | Closes connections that have not been used for this time |
| **Time zone** | The time zone in which times are displayed |
| **Startup SQL** | SQL that runs at the start of each session, for example `SET ROLE reader` |

: The read-only option prevents accidental changes. To rule out changes completely, connect as a database user without write permission. The startup SQL is stored without encryption, so do not enter passwords in it.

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

## Databases in AWS #aws
where: + > Find in AWS Account

You can search your AWS account for RDS, Aurora, ElastiCache and DynamoDB databases and add them as data sources.

1. Select an AWS profile and the regions to search.
2. In the list, select the databases to add.

AWS does not provide passwords or SSH servers, so you have to enter them manually.

## Folders and order

You can organize data sources in folders. Click the **+** button in the explorer to create a folder, and then drag data sources into it. To change the order, drag a data source up or down.

To share the settings of a data source with someone else, select the data source and press {=secondary-c}. When the other person pastes the copied text into their explorer, the same data source is added. The password is not copied.
