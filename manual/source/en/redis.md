# Redis
Keys as a tree, with their values beside them.

## Browse keys #browse

Double-click a database in the explorer. The folders come from the colons in the names, so `user:ada` is in `user`. The field at the top takes a
pattern such as `user:*`, and the list beside it a type.

![Keys that start with user, and the fields of one](redis)

ripgrip reads the names in small steps with `SCAN`, so it doesn't block the server.

## Change keys #edit

The buttons above the list make a new key, change the expiry, or delete keys. The context menu can also rename and copy one. An expiry is
written as `90s`, `15m`, `2h` or `7d`.

Values are edited [like rows](editing): fields of a hash, members of a set, entries of a list.

: Texts above 1 MiB can't be edited. Entries of a stream can be added and deleted, but not changed.

## Streams and channels #streams

For a stream, there is a list of its consumer groups. You can create and move groups, and acknowledge pending entries or hand them to
another consumer.

**Show Channels** in the menu of the data source listens to channels and sends messages.

## What uses the memory #memory
where: Right-click a database > Analyze Memory

The largest keys, and the memory by name pattern, type and expiry. In the picture, one key named `jobs` takes 70 percent.

![The memory by name pattern](redis-memory)

: The first 100,000 keys are measured, which is a fair sample. **Read All Keys** measures the rest.
