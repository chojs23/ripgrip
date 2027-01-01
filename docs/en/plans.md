# Query plans

A query plan describes the order and the methods in which the database processes a query.

## Show a plan #explain
menu: Run > Explain Plan
key: explain

The plan of the statement at the caret is displayed as a tree. The query itself does not run, so all numbers are estimates.

![The plan of a query in SQLite](plan)

The innermost steps of the tree run first. For most databases, the cost, the number of rows and the share of the total are also displayed for each step.

## Measure a query #measure
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, DuckDB

To see the actual number of rows and the actual times, click the arrow beside the plan button and select **Run and Measure, Then Undo**.

: Sequence values are not reset by the rollback. Actions that a function performs outside the database are not undone either.
