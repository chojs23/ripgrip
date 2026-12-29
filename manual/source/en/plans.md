# Query plans
A plan shows how the server gets the rows of a query, and why it takes as long as it does.

## Explain a query #explain
menu: Run > Explain Plan
key: explain

The plan of the statement at the caret opens as a tree. The query itself does not run, so all numbers are estimates.

![The plan of a query in SQLite](plan)

Read it from the inside out: the deepest lines run first. For most servers, there are also the cost and number of rows
of each step. A step that takes most of the time stands out by its share.

## Measure a query #measure

The arrow beside the button for plans has **Run and Measure, Then Undo**. It runs the statement for real, with the actual rows and times, and
then rolls it back. That also works for `UPDATE` and `DELETE`.

for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

: Rolling back doesn't return numbers that a sequence has given out, and
what a function does outside of the database stays done.
