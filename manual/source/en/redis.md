# Redis

## Browse keys #browse

Double-click a database in the explorer to view its keys. Keys are grouped into folders by the colons in their names. For example, `user:ada` is displayed in the folder `user`. You can filter the keys by type and by a pattern such as `user:*`.

![Keys that start with user, and the fields of one](redis)

The keys are read with the `SCAN` command.

## Edit keys #edit

With the buttons above the list, you can add and delete keys and change their expiry. Enter the expiry in the format `90s`, `15m`, `2h` or `7d`. To rename or copy a key, right-click it.

You can edit the fields of a hash, the members of a set and the entries of a list in the same way as the [rows of a table](editing).

: Strings larger than 1 MiB cannot be edited. Stream entries can be added and deleted, but not changed.

## Redis Cluster #cluster

To connect to a Redis Cluster, enter the address of one of its servers. The other servers are found automatically.

: Commands with several keys, such as `DEL` and `MSET`, are split up if the keys are on different servers. They are then not atomic.

## Streams and channels #streams

When you open a stream, its consumer groups are also displayed. You can create consumer groups and change their position. Pending entries can be acknowledged or assigned to another consumer.

To subscribe to channels or send messages, right-click the data source and select **Show Channels**.

## Memory analysis #memory
where: Right-click a database > Analyze Memory

You can find out which keys use the most memory. The largest keys are listed, along with the memory usage by name pattern, type and expiry.

![The memory by name pattern](redis-memory)

: The result is an estimate based on up to 100,000 keys. To include the remaining keys, click **Read All Keys**.
