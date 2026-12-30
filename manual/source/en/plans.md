# Query plans

## Show a plan #explain
menu: Run > Explain Plan
key: explain

This shows the plan of the statement at the caret as a tree. The database does not execute the query, so all numbers are estimates.

![The plan of a query in SQLite](plan)

The steps at the deepest level run first. For most databases, the tree also shows the cost, the number of rows and the share
of the total for each step.

## Measure a query #measure
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

Click the arrow beside the plan button and choose **Run and Measure, Then Undo**. ripgrip runs the statement, measures the actual rows and times, and rolls it back. You can also use this for `UPDATE` and `DELETE`.

: A rollback does not return sequence values, and it does not undo what a function has done outside the database.
