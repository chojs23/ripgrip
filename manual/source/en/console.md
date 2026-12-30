# Query console

You write and run SQL in a console. Each console belongs to a data source. The text is saved automatically.

![A console after three statements, one of them with an error](console-ran)

## Run statements #run
menu: Run > Execute or Submit
key: run

{run} runs the statement at the caret, or the selected text. The statement that will run has a green frame.

After the statement has run, its status is shown in front of it and the elapsed time after it. If a statement fails, hover
over the status icon to read the error. The status and the time disappear when you edit the statement.

If the caret is in a subquery, ripgrip asks which part to run.

![The choice between the subquery and the whole statement](console-choose)

To always run the same part, go to **Settings** > **SQL Editor** and choose the whole statement, the innermost query,
everything from the caret, or the whole text.

To stop a query, click the square button beside the green arrow.

## Results

The result of each query opens in a tab below the console. The tab is named after the table. To use another name, write a
comment above the query.

```sql
-- Best customers since July
> SELECT customer_id, sum(total)
> FROM orders
> WHERE created_at >= '2026-07-01'
> GROUP BY customer_id;|>
```

When you run the query again, the result is replaced. To keep a result, right-click its tab and choose **Pin Tab**. **Open in
New Tab** moves the result to its own tab, and **Compare With…** compares it with another result.

If a query reads from one table and the result includes the primary key, you can [edit](editing) the rows.

## Results below statements #below
menu: Run > Results Below Their Statements

With this option, up to 10 rows of each result are shown directly below the statement. To show the result in the panel
instead, click the button in its corner.

![Two queries, each with its result below it](console-below)

## Transactions

With **Tx: Auto**, each statement is committed immediately. With **Tx: Manual**, you commit with the check mark button and
roll back with the arrow button beside it. If you leave a transaction open, ripgrip shows a reminder.

## Session and schema

Select the default schema in the list at the top right. `USE` and `SET search_path` change it too.

Click the name of the data source to use the console with another data source or with the session of another console.
Consoles with the same session share temporary tables and transactions.

## Parameters

If a query contains `:name`, `?` or `$1`, ripgrip asks for the values when you run it. The values from the last run are
filled in.

![Two parameters, and the query with their values](console-parameters)

Quotes are added automatically. To enter an expression such as `now()`, tick **SQL**. If you use another format such as
`${name}`, add an example of it in the settings.

## History
menu: Run > Query History
key: history

The history lists all queries that were run on the data source, with the latest first. Press {=enter} to insert a query into
the console.

![Earlier queries, and a preview of the selected one](console-history)

## Output

The **Output** tab lists the executed statements with the elapsed time, the number of rows and the messages of the server. To
see the queries that ripgrip sends itself, open **SQL Log** in the **Run** menu.
