# Compare

## Compare structure #structure
where: Right-click a schema > Compare Structure

Choose which schema to change. The SQL below contains the changes for all ticked differences. Differences that would delete
data are not ticked by default.

![Staging would be changed to match shop](compare-structure)

Click **Apply…** to run the SQL, or **Open in Console** to edit it first.

: Both schemas must be of the same database type. The order of columns is not compared.

## Compare data #data
where: Right-click a table > Compare Data

Rows are matched by the primary key. New rows are green and deleted rows are gray. Changed cells show both values. You can
preview the SQL and submit it in the same way as [edits](editing#submit).

![The rows that differ, with the old and new values](compare-data)

To compare only some of the rows, enter a condition. Up to 10,000 differences are shown.

## Compare results #results
where: Right-click a tab of a result > Compare With

This compares the loaded rows of two results. The results can be from different data sources.

## Compare texts #texts
menu: Edit > Compare With

You can compare a console or file with another one or with the clipboard. Click an arrow to copy a line to the other side.

![A console and the clipboard](compare-texts)
