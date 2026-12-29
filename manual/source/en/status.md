# Server status
What the server is doing at the moment, who is connected, and who waits for whom.

## Overview
where: Right-click a data source > Show Status

The numbers and the list below reload every 5 seconds. The button with the clock turns that off.

![The status of a PostgreSQL server](status)

| Database | What you see |
| --- | --- |
| PostgreSQL, MySQL and relatives, SQL Server | Sessions, locks, slowest statements |
| Redis | Memory, clients, slow commands |
| MongoDB | Running operations |
| SQLite | Size and settings of the file |
| DynamoDB | Tables, indexes and their capacity |

## Stop a query #stop

Select a session. The first button on the right stops its query, the second one closes the whole connection. ripgrip shows whose
session it is and asks first.

: Not on a read-only data source. SQL Server can only close the connection.

## Locks

Each line is a session that waits, or that others wait for. In the picture, the second session waits for
the first, and the third for the second. So the first is the one to look at.

![Who waits for whom](locks)
