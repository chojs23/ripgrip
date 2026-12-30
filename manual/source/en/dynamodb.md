# DynamoDB

## Connect

Choose an AWS profile and a region, or enter an access key. For DynamoDB Local, enter the endpoint
`http://localhost:8000`.

## Items

You can edit items like the rows of a [table](editing). Click **New Attribute…** to add an attribute. To remove an attribute,
clear its cell.

: You can submit up to 100 items at once. Key attributes cannot be changed.

## Console

The console uses PartiQL.

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

If the condition does not include the key of the table or of an index, DynamoDB reads the whole table. AWS charges for all the
data that is read.

The size, indexes and capacity of the tables are shown in the [server status](status).
