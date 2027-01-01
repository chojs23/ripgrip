# Compare

## Compare structure #structure
where: Right-click a schema > Compare Structure

You can view the differences between two schemas and change one of them to match the other.

1. Select the schema to change.
2. Select the differences to apply. Differences that would delete data are not selected by default.
3. Check the SQL at the bottom and click **Apply…**. To edit the SQL before you run it, click **Open in Console**.

![Staging would be changed to match shop](compare-structure)

To compare two tables, views or routines, select both in the explorer, right-click them and select **Compare Structure…**.

If the schema to change consists of [SQL files](data-sources#sql-files), click **Update Files…** to write the differences to the files.

: Both schemas must belong to the same type of database. The order of columns is not compared.

## Compare data #data
where: Right-click a table > Compare Data

Rows of two tables that have the same primary key are compared with each other. Added rows are displayed in green and deleted rows in gray. Cells with different values show both values.

![The rows that differ, with the old and new values](compare-data)

To apply the differences to a table, check the SQL and submit it in the same way as when you [edit data](editing#submit). To compare only some of the rows, enter a condition. Up to 10,000 differences are displayed.

## Compare results #results
where: Right-click a tab of a result > Compare With

You can compare two query results, even if they come from different data sources. Only the rows that are loaded are compared.

## Changes since the last run #runs
menu: Run > Run Again and Show Changes

You can run a query again and see which rows have changed since the last run. Click **Run Again and Show Changes** below the result.

![The rows that have changed since the last run](query-changes)

To return to the result, click **Back to All Rows**.

## Compare texts #texts
menu: Edit > Compare With

You can compare the text of a console or file with another console, another file or the clipboard. Click an arrow to copy the line to the other side.

![A console and the clipboard](compare-texts)
