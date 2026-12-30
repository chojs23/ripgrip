# Import and export

## Export rows #export
where: Button with an arrow, above a table or result

Choose a format and a file. ripgrip exports all rows of the query, including the rows it has not loaded yet. The formats are CSV, TSV, Excel,
JSON, SQL INSERT, Markdown, HTML and XML.

## Copy rows #copy

{=secondary-c} copies the selected cells in a format that you can paste into a spreadsheet. For other formats, right-click
and choose **Copy Rows As**. **Copy for IN** copies the values as a list for an `IN` condition:

```sql
('Seoul', 'Lyon', 'Osaka')
```

## Import a file #import
where: Right-click a table > Import File

You can import CSV files and Excel or LibreOffice sheets. ripgrip matches columns by name, and you can assign the others yourself. If a line has an error, ripgrip shows you the line and imports no rows.

![A CSV file, with a column of the table for each field](import)

To create a new table from a file, right-click a schema and choose **Import File as New Table…**. ripgrip takes the column names and types from the file.

## CSV formats #csv
menu: File > CSV Formats

You can create formats with a different delimiter, quote character or encoding. The example shows the result of the current
settings.

![A format with semicolons](csv-formats)

## Copy a table to another database #copy-table
where: Right-click a table > Copy Table to

The databases can be of different types, for example PostgreSQL and SQLite. You can also drag the table to the other data
source.

ripgrip copies the columns, the primary key and the indexes. It does not copy foreign keys, check constraints or triggers.

To copy a query result, open its export menu and choose **Table of a Data Source…**.

## Dumps
where: Right-click a schema or table > Dump to SQL File

A dump saves the structure, the rows or both as a `.sql` file. If you have installed `pg_dump` or `mysqldump`, you can use it for the dump. To restore a dump, choose **Restore a Backup…**. To run other scripts, choose **Run SQL File…**.

## Export with related rows #related
where: Right-click a row > Export with Related Rows

This exports the selected rows together with the rows that foreign keys link to them. For an order, these are the
customer, the order items and the products. You can use it to copy a small part of a production database to a test database.

![One order, with rows of three more tables](related)

You cannot leave out tables with a pale tick, because other rows refer to them. You can choose the other tables. ripgrip replaces the values of the columns in **Mask Values** with made-up names, emails or other data.

: This works for PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server and SQLite. ripgrip follows only foreign keys.
