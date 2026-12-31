# Query console

A console is an editor in which you write and run SQL. Each console belongs to a data source, and its text is saved automatically. To rename a console, right-click it in the explorer and select **Rename…**.

![A console after three statements, one of them with an error](console-ran)

## Run statements #run
menu: Run > Execute or Submit
key: run

Press {run} to run the statement at the caret. If you have selected text, only the selection runs. The statement that will run is marked with a green frame.

After the statement has run, its status is displayed in front of it and the elapsed time after it. If an error occurred, hover over the status icon to see the error message.

If the caret is inside a subquery, you can choose whether to run the subquery or the whole statement.

![The choice between the subquery and the whole statement](console-choose)

To always run the same part, go to **Settings** > **SQL Editor** and select one of the following:

- The whole statement at the caret
- The innermost query at the caret
- Everything from the statement at the caret to the end
- The whole text

To stop a running query, click the square button beside **Execute**.

## Results

Query results are displayed in tabs below the console. By default, a tab is named after the table. If you write a comment above the query, the comment is used as the name.

```sql
-- Best customers since July
> SELECT customer_id, sum(total)
> FROM orders
> WHERE created_at >= '2026-07-01'
> GROUP BY customer_id;|>
```

If you run the query again, the new result replaces the previous one. Right-click a result tab to use the following commands:

- **Pin Tab** keeps the result when you run the query again.
- **Open in New Tab** moves the result to a separate tab.
- **Compare With…** compares the result with another one.

If the result comes from a single table and includes the primary key, you can [edit](editing) the data in the result.

To view the query of a result, click **Show Query** in the toolbar. You can copy the query, or select **Go to Query** to find it in the console.

## Results below statements #below
menu: Run > Results Below Their Statements

If you turn on this option, up to 10 rows of each result are displayed directly below the statement. To view the result in the panel, click the button in the corner of the result.

![Two queries, each with its result below it](console-below)

## Transactions

By default, **Tx: Auto** is selected and each statement is committed after it runs. To run several statements in one transaction, select **Tx: Manual**. You can then commit with the check mark button and roll back with the arrow button beside it. The isolation level is selected in the same list.

In PostgreSQL, if a statement fails, only that statement is rolled back and you can continue the transaction.

If a transaction stays open for a long time, a notification is displayed. If you close a console with an open transaction, the transaction is rolled back.

## Session and schema

Select the default schema from the list at the bottom right of the editor. Running `USE` or `SET search_path` also changes the default schema.

To use the console with another data source, click the name of the data source. You can also select the session of another console there. Consoles that use the same session share temporary tables and transactions.

## Parameters

If a query contains parameters such as `:name`, `?` or `$1`, a window for entering the values opens when you run it.

![Two parameters, and the query with their values](console-parameters)

Quotes are added automatically. To enter an SQL expression such as `now()`, select **SQL**. To use parameters in another format such as `${name}`, add an example of the format in the settings.

## History
menu: Run > Query History
key: history

You can view the queries that you have run on a data source, starting with the latest. Select a query and press {=enter} to insert it into the console, or {=shift-delete} to delete it from the history.

![Earlier queries, and a preview of the selected one](console-history)

## Output

The **Output** tab displays the statements that were run, along with the elapsed time, the number of rows and the server messages. To view the queries that ripgrip runs internally, select **SQL Log** from the **Run** menu.
