# Tables and schemas

## Modify a table #modify
where: Right-click a table > Modify Table
key: explorer.modify

You can change the structure of a table without writing SQL. Make your changes on the tabs for columns, indexes, foreign keys and checks. The SQL that will be run is displayed at the bottom, where you can also edit it.

![A new column, and the statement that adds it](modify-table)

To create a table, right-click a schema and select **New Table…**.

SQLite and DuckDB cannot change some parts of an existing table directly. In this case, ripgrip creates a new table with the changes, copies the data and replaces the old table with it.

## Rename, truncate and drop #drop
key: explorer.rename explorer.drop

When you rename, truncate or drop an object, a confirmation window with the SQL is displayed first.

You can also select several objects to drop them together, or several tables to truncate them. The foreign keys determine the order.

## Views, routines and triggers #routines

Views, routines, triggers and other objects are written as SQL.

- To create an object, right-click a schema and select the type of object in **New in Console**. To create a trigger, right-click its table and select **New Trigger in Console**.
- To change an object, select it and press {explorer.ddl} to open its DDL. Edit the SQL and click **Submit**.
- To change the comments of a view and its columns, or of a routine, right-click it and select **Modify…**. This is available for PostgreSQL, SQL Server, and the routines of MySQL and MariaDB.
- To call a routine, right-click it and select **Call in Console**. You enter the arguments when you run it.

: The definitions of Redshift objects cannot be edited.

## Changes to large tables #locks

When you change the structure of a large table, other users might not be able to use the table until the change is complete. A [warning](safe-changes#risky) is displayed before such a change is run.
