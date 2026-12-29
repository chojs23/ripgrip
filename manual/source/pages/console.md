# Query console
A console is a text full of SQL that belongs to a data source. It is saved while you type and is there again after a restart.

![A console after three statements, one of them with an error](console-ran)

## Run
menu: Run > Execute or Submit
key: run

{run} runs the statement at the caret, or what you have selected. The green frame shows it before you press the key.

Afterwards there is a mark beside each statement that ran, and its time behind it. Hover over the mark of a failed one to
read the error. Both disappear when you change the statement.

Inside a subquery, ripgrip asks which part you mean:

![The choice between the subquery and the whole statement](console-choose)

In **Settings** > **SQL Editor** you can set that it always takes the whole statement, the innermost query, everything from the
caret on, or the whole text.

The square button beside the green arrow stops a query.

## Results

Each query has its own tab at the bottom, named after its table. A comment above the query gives it a better name:

```sql
-- Best customers since July
> SELECT customer_id, sum(total)
> FROM orders
> WHERE created_at >= '2026-07-01'
> GROUP BY customer_id;|>
```

The next run replaces the results. Right-click a tab and choose **Pin Tab** to keep one, or **Open in New Tab** to
give it a tab of its own. **Compare With…** shows the differences to another result.

If a query reads from one table and has its primary key, you can [edit](editing) the result.

## Results below their statements #below
menu: Run > Results Below Their Statements

This shows up to 10 rows of each result inside the text, like a notebook. The button at the corner moves a result to the panel.

![Two queries, each with its result below it](console-below)

## Transactions

**Tx: Auto** commits each statement by itself. Switch to **Tx: Manual**, and nothing is final until you click the check mark. The arrow
beside it rolls everything back. ripgrip reminds you of a transaction that you leave open.

## Session and schema

The list at the top right sets the schema that names without a prefix belong to. `USE` and `SET search_path` change it, too.

A click on the data source lets the console run on another one, or in the session of another console. Two consoles in one session
share their temporary tables and transactions.

## Parameters

A query with `:name`, `?` or `$1` asks for the values. The next time, your last values are filled in already.

![Two parameters, and the query with their values](console-parameters)

Values are quoted as they need to be. Tick **SQL** to put in an expression such as `now()`. For other forms, such as
`${name}`, add an example in the settings.

## History
menu: Run > Query History
key: history

Everything you have run on this data source, newest first. {=enter} puts a query into the console.

![Earlier queries, and a preview of the selected one](console-history)

## Output

The tab **Output** lists every statement with its time, the number of rows, and the messages of the server.
**SQL Log** in the menu **Run** also has the queries that ripgrip itself sends.
