# Import and export
Between a database and a file, or from one database straight into another.

## Export rows #export
where: Button with an arrow, above a table or result

Choose a format and a file. ripgrip writes all rows of the query, not only the loaded ones. There are CSV, TSV, Excel, JSON, SQL inserts,
Markdown, HTML and XML.

## Copy rows #copy

{=secondary-c} copies the selected cells for a spreadsheet. **Copy Rows As** in the context menu has the other formats, and
**Copy for IN** makes a list for a condition:

```sql
('Seoul', 'Lyon', 'Osaka')
```

## Import a file #import
where: Right-click a table > Import File

ripgrip reads CSV files and the sheets of Excel and LibreOffice. It matches the columns by name, and you correct what it didn't find.
Either all rows are imported or none, and an error names the line.

![A CSV file, with a column of the table for each field](import)

To make a new table from a file, right-click a schema and choose **Import File as New Table…**. Names and types come from the file.

## Your own CSV formats #csv
menu: File > CSV Formats

For files with another delimiter, quotes or encoding. The sample below shows what the file will look like.

![A format with semicolons](csv-formats)

## Copy a table to another database #copy-table
where: Right-click a table > Copy Table to

Works between different kinds of databases as well, for example from PostgreSQL to SQLite. You can also drag the table onto the other data source.

The columns, primary key and indexes come along. Foreign keys, checks and triggers don't.

A result can be copied the same way: **Table of a Data Source…** in its menu for exports.

## Dumps
where: Right-click a schema or table > Dump to SQL File

Writes a `.sql` file with the structure, the rows, or both. If `pg_dump` or `mysqldump` is installed, ripgrip can also use that. **Restore a
Backup…** reads such files back, and **Run SQL File…** runs any other script.

## Export with related rows #related
where: Right-click a row > Export with Related Rows

Takes a few rows and everything that belongs to them, for example an order with its customer, its items and their products. That
is handy for rebuilding a bug from production on your own computer.

![One order, with rows of three more tables](related)

Tables with a pale tick are needed, as other rows refer to them. The rest is up to you. Under **Mask Values** you choose the columns that get
made-up values, such as names and emails.

: For PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server and SQLite. ripgrip only follows foreign keys.
