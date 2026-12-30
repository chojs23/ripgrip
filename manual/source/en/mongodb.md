# MongoDB

## Collections

Collections are displayed as tables. You can enter a condition and a sort order in the two fields at the top, using the syntax of `find` and `sort`.

You can edit cells, and add and remove fields. Changes are submitted in the same way as in [tables](editing). Objects and arrays open in the value panel.

![A collection with a filter and an order](mongodb)

: In MongoDB, transactions are only available on replica sets. On other servers, changes are saved one by one.

## Console

You can run Mongo shell commands such as the following in a console:

- `db.orders.find({status: "new"}).sort({total: -1})`
- `show collections`
- `use store`

JavaScript variables and loops are not supported.

![An aggregation and its result](mongodb-console)

## Replica sets and logins #replica-sets

To connect to a replica set, enter its servers in **Host**, separated by commas. Data is read from the primary server. To read from another server, select it in **Read from**.

Instead of a password, you can select a client certificate, LDAP, Kerberos, AWS IAM or a login in the browser (OIDC) in **Login**.

## Import and export #files

JSON files use the same format as `mongoexport`, so the types of dates and IDs are preserved.
