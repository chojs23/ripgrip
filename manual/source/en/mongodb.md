# MongoDB
Collections look like tables, and the console takes the calls of the Mongo shell.

## Collections

The fields above the documents are those of `find` and `sort`, with the same syntax. You can edit cells, add and remove fields, and
submit as with a [table](editing). A cell with an object or list opens in the value panel.

![A collection with a filter and an order](mongodb)

: Without a replica set, MongoDB has no transactions. Changes are then saved one after the other.

## Console

One chain of calls at a time, such as `db.orders.find({status: "new"}).sort({total: -1})`. Also `show collections`, `use store` and the other
usual commands. It is not a JavaScript console, so there are no variables or loops.

![An aggregation and its result](mongodb-console)

## Import and export #files

JSON files are written like those of `mongoexport`, so dates and ids keep their type.
