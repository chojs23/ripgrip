# Redis

## Browse keys #browse

Double-click a database in the explorer to see its keys. ripgrip groups the keys by the colons in their names, so `user:ada` is in the
folder `user`. You can filter the keys with a pattern such as `user:*` and by type.

![Keys that start with user, and the fields of one](redis)

ripgrip reads the keys in small steps with `SCAN` and does not block the server.

## Edit keys #edit

Use the buttons above the list to create a key, change its expiry or delete it. To rename or copy a key, right-click it. Enter
the expiry in the format `90s`, `15m`, `2h` or `7d`.

You can edit the fields of a hash, the members of a set and the entries of a list [like the rows of a table](editing).

: You cannot edit strings larger than 1 MiB. You can add and delete stream entries, but you cannot change them.

## Streams and channels #streams

For a stream, ripgrip also shows the consumer groups. You can create groups, change their position, and acknowledge pending
entries or assign them to another consumer.

To subscribe to channels and send messages, right-click the data source and choose **Show Channels**.

## Memory analysis #memory
where: Right-click a database > Analyze Memory

This lists the largest keys and shows the memory by name pattern, type and expiry. In the picture, the key `jobs` uses 70% of
the memory.

![The memory by name pattern](redis-memory)

: The result is an estimate based on up to 100,000 keys. Click **Read All Keys** to include the remaining keys.
