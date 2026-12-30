# DynamoDB

## Connect

Select an AWS profile and a region, or enter an access key. To connect to DynamoDB Local, enter `http://localhost:8000` as the endpoint.

## Items

You can edit items in the same way as the rows of a [table](editing). To add an attribute, click **New Attribute…**. To remove an attribute, clear its cell.

: You can submit up to 100 items at a time. Key attributes cannot be changed.

## Console

Queries in the console are written in PartiQL.

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

If the condition does not include the key of the table or of an index, DynamoDB reads the whole table. In this case, AWS charges you for all the data that is read.

You can view the size, indexes and capacity of the tables in the [server status](status).
