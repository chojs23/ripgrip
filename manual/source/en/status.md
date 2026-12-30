# Server status

## Overview
where: Right-click a data source > Show Status

The status is refreshed every 5 seconds. Click the clock button to turn this off.

![The status of a PostgreSQL server](status)

| Database | Contents |
| --- | --- |
| PostgreSQL, CockroachDB, Redshift, MySQL, MariaDB, SQL Server | Sessions, locks, slowest statements |
| Redis | Memory, clients, slow commands |
| MongoDB | Running operations |
| SQLite | File size and settings |
| DynamoDB | Tables, indexes and capacity |

## Stop a query or session #stop

Select the session. The first button on the right stops the query, and the second button closes the connection. ripgrip shows
the session and asks before it stops it.

: This is not possible with a read-only data source. On SQL Server, you can only close the connection.

## Locks

The list shows the sessions that wait for a lock and the sessions that hold it. In the picture, the second session waits for
the first, and the third session waits for the second.

![Who waits for whom](locks)
