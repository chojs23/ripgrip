# Server status

## Overview
where: Right-click a data source > Show Status

You can view the activity and usage of a server.

![The status of a PostgreSQL server](status)

| Database | Contents |
| --- | --- |
| PostgreSQL, CockroachDB, Redshift, MySQL, MariaDB, SQL Server, Oracle | Sessions, locks, slowest statements |
| Redis | Memory, clients, slow commands |
| ClickHouse | Running queries, mutations, slowest statements |
| MongoDB | Running operations |
| SQLite, DuckDB | File size and settings |
| DynamoDB | Tables, indexes and capacity |

The status is refreshed every 5 seconds. To turn off the automatic refresh, click the clock button.

## Stop a query or session #stop

You can stop a running query or close the connection of a session. Select the session and click one of the buttons on the right. The first button stops the query, and the second button closes the connection.

: These commands are not available for read-only data sources. On SQL Server, you can only close the connection. On ClickHouse, you can only stop the query.

## Locks

The list contains the sessions that are waiting for a lock and the sessions that hold it.

![Who waits for whom](locks)
