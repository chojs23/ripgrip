# Server status

## Overview
where: Right-click a data source > Show Status

You can view the activity and usage of a server. The information depends on the database.

![The status of a PostgreSQL server](status)

| Database | Contents |
| --- | --- |
| PostgreSQL, CockroachDB, Redshift, MySQL, MariaDB, SQL Server | Sessions, locks, slowest statements |
| Redis | Memory, clients, slow commands |
| MongoDB | Running operations |
| SQLite | File size and settings |
| DynamoDB | Tables, indexes and capacity |

The status is refreshed every 5 seconds. To turn off the automatic refresh, click the clock button.

## Stop a query or session #stop

You can stop a running query or close the connection of a session. Select the session and click one of the buttons on the right. The first button stops the query, and the second button closes the connection. A confirmation window with information about the session is displayed first.

: These commands are not available for read-only data sources. On SQL Server, you can only close the connection.

## Locks

You can check whether sessions are waiting for other sessions. The list contains the sessions that are waiting for a lock and the sessions that hold it.

![Who waits for whom](locks)

In this example, the second session is waiting for the first one, and the third session is waiting for the second one.
