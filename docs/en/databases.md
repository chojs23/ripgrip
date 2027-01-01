# Supported databases

You can view and edit data, run queries, create charts and export data with all supported databases. Other features depend on the database, as shown in the following table. For [MongoDB](mongodb), [Redis](redis) and [DynamoDB](dynamodb), see their own pages.

| | PostgreSQL | CockroachDB | Redshift | MySQL, MariaDB | SQLite | DuckDB | ClickHouse | SQL Server | Oracle |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| [Undo executed changes](safe-changes#undo) | yes | yes | | yes | yes | yes | | yes | yes |
| [Measured plans](plans#measure) | yes | yes | | yes | | yes | | yes | |
| [Debugger](debugger) | yes | | | | | | | | |
| [Modify tables in a dialog](schemas) | yes | yes | partly | yes | yes | yes | partly | yes | yes |
| [Diagrams](diagrams) | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| [Compare structure](compare#structure) | yes | yes | | yes | yes | yes | | yes | yes |
| [SQL files as a data source](data-sources#sql-files) | yes | yes | partly | yes | yes | yes | yes | yes | yes |
| [Dumps](import-export#dumps) | yes | yes | | yes | yes | yes | | yes | yes |
| [Test data](test-data) | yes | yes | | yes | yes | yes | yes | yes | yes |
| [Find in Data](search#in-data) | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| [Database check](check) | yes | yes | | yes | yes | | | yes | yes |
| [Users and permissions](permissions) | yes | yes | | yes | | | | yes | |
| [Locks](status#locks) | yes | yes | yes | yes | | | | yes | yes |
| [Joined data sources](data-sources#joined) | yes | yes | yes | yes | yes | yes | yes | yes | yes |

## Tested versions #versions

ripgrip is tested with PostgreSQL 17, CockroachDB 25.4, ClickHouse 24.8 to 26.12, MySQL 8.4, MariaDB 10.6 and 11.8, SQL Server 2022, Oracle 21c and 26ai, MongoDB 8, Redis 5 to 8 and DynamoDB Local.

Support for Redshift is based on the Redshift documentation. It has not been tested with a real cluster yet.

## DuckDB #duckdb

DuckDB 2.0 is included in ripgrip. Select a file, or leave **File** empty to work in memory. Tables in memory are deleted when you close ripgrip.

: While a DuckDB file is open in ripgrip, other programs cannot open it. To share the file with programs that only read it, select **Read-only** on the Options page of the data source.

## ClickHouse #clickhouse

ripgrip connects to ClickHouse over HTTP, on port 8123, or on port 8443 with TLS.

You can edit rows in the tab of a table. ClickHouse has no transactions, so changes are saved one by one. Columns of the sorting key cannot be changed, and neither can rows that exist more than once.

: ClickHouse versions before 26.3 display stored times in the time zone of the server, even if you select another **Time zone** in the options.

## Oracle #oracle

ripgrip connects to Oracle 12 or later, without the Oracle client. The included driver from Oracle is still a beta version.

Enter the service name or the SID in **Service**. To log in as an administrator, enter a user such as `sys as sysdba`.

Oracle commits the transaction with each change to the structure, so you cannot roll back such changes.

To view the [server status](status), the user needs the permission `SELECT ANY DICTIONARY` or the role `SELECT_CATALOG_ROLE`.

: On servers before version 23, a query can call a function that changes data, even if the data source is **Read-only**.

## Authentication #sign-in

You can sign in with a user name and password. If the server supports it, you can also use a certificate. Connections over SSH are available for all databases.

For SQL Server, you can also select one of the following methods in **Login** on the Options page of the data source:

- **Azure CLI**: the Microsoft Entra account with which you are logged in to `az`
- **Browser (Entra ID)**: a Microsoft Entra account that you select in the browser. Requires the client ID of an app with the redirect URI `http://localhost`
- **Service principal**: an app in Microsoft Entra, with its client ID and client secret
- **Windows account**: the account of the current user, on Windows
- **Kerberos**: the ticket from `kinit`, on macOS and Linux

The logins with Microsoft Entra and the Windows account have not been tested with Azure SQL or in a real Windows domain yet.

IAM authentication for RDS and Redshift is not supported.
