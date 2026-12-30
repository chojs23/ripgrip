# MongoDB

## Collections

A collection is shown as a table. Enter a filter and a sort order in the two fields above it, with the syntax of `find` and
`sort`. You can edit cells, add and remove fields, and submit the changes as in a [table](editing). Objects and arrays open in
the value panel.

![A collection with a filter and an order](mongodb)

: MongoDB supports transactions only on replica sets. On other servers, the changes are saved one by one.

## Console

You can run calls of the Mongo shell such as `db.orders.find({status: "new"}).sort({total: -1})`, and commands such as
`show collections` and `use store`. JavaScript variables and loops are not supported.

![An aggregation and its result](mongodb-console)

## Import and export #files

JSON files use the format of `mongoexport`, so dates and ids keep their types.
