# Import and export

## Export rows #export
where: Button with an arrow, below a table or result

You can save a table or a query result as a file. Select a format and a file to export all rows, including rows that have not been loaded yet.

The supported formats are CSV, TSV, Excel, JSON, SQL INSERT, SQL UPDATE, Markdown, HTML and XML. SQL UPDATE is available for rows of a single table that include the primary key.

To export several tables, select them in the explorer, right-click them and select **Export Data…**. Each table is saved as a separate file in the folder that you select.

In **Options** at the bottom of the export menu, you can add column names, row numbers or a `CREATE TABLE` statement (**Table Definition**), swap rows and columns, or leave out computed columns. Copied rows use the same options.

## Copy rows #copy

Select cells and press {=secondary-c} to copy them in a format that you can paste into a spreadsheet. To copy them in another format, right-click and select **Copy Rows As**.

If you select **Copy for IN**, the values are copied as a list that you can use in an `IN` condition.

```sql
('Seoul', 'Lyon', 'Osaka')
```

## Import a file #import
where: Right-click a table > Import File

You can add data from a CSV file or an Excel or LibreOffice sheet to a table. Columns with the same name are matched automatically. You can assign the remaining columns manually.

![A CSV file, with a column of the table for each field](import)

If the file contains an error, the line number is displayed and no rows are added.

To create a new table from a file, right-click a schema and select **Import File as New Table…**. The names and types of the columns are determined from the contents of the file.

## CSV formats #csv
menu: File > CSV Formats

You can add CSV formats with a specific delimiter, quote character and encoding.

![A format with semicolons](csv-formats)

## Copy a table to another database #copy-table
where: Right-click a table > Copy Table to

You can copy a table to another database. The databases can be of different types, for example PostgreSQL and SQLite. You can also drag the table to another data source in the explorer. To copy several tables at once, select them first.

The columns, the primary key and the indexes are copied along with the data. Foreign keys, check constraints and triggers are not copied.

To copy a query result to another database, select **Table of a Data Source…** from the export menu of the result.

## Dumps
where: Right-click a schema or table > Dump to SQL File

You can save the structure and data of a database as a `.sql` file. It is also possible to save only the structure, only the data or only the tables that you select. If `pg_dump` or `mysqldump` is installed, you can use it to create the dump.

To restore a dump, select **Restore a Backup…**. To run other SQL scripts, select **Run SQL File…**. If you select several files, they run in the order of their names.

To run SQL files on several databases, select **Run** > **Run SQL Files…** and add the files and the databases. The databases are processed one after another. To use the same files and databases again, enter a name and click **Save Configuration**.

## Export with related rows #related
where: Right-click a row > Export with Related Rows

When you export selected rows, you can include the rows of other tables that are linked to them by foreign keys. For example, if you select an order, its customer, order items and products are exported as well.

![One order, with rows of three more tables](related)

Select the tables to include from the list. Tables with a pale check mark cannot be excluded because other rows refer to them.

If you do not want to export values such as names or email addresses, select the columns in **Mask Values**. Made-up values are then saved instead of the real ones.

: This feature is available for PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, Oracle, SQLite and DuckDB. Only rows that are linked by foreign keys are included.
