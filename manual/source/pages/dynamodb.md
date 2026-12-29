# DynamoDB
Tables and items, with PartiQL in the console.

## Connect

Choose the profile of your AWS settings and the region, or enter an access key. For DynamoDB Local, the endpoint is
`http://localhost:8000`.

## Items

Items are edited like the rows of a [table](editing). **New Attribute…** adds an attribute, and setting a cell to empty removes it.

: Up to 100 items are submitted at once. The attributes of the key can't be changed.

## Console

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

Without the key of the table or an index in the condition, DynamoDB reads the whole table, and you pay for that.

The [status](status) shows the tables with their size, indexes and capacity.
