# Compare
Finds the differences between two schemas, tables, results or texts, and writes the SQL that removes them.

## Structure
where: Right-click a schema > Compare Structure

Choose which side changes. Every difference has a tick, and the SQL below contains what is ticked. Differences that would delete data are not
ticked at first.

![Staging would be changed to match shop](compare-structure)

**Apply…** runs it, and **Open in Console** lets you change it before.

: Both schemas need the same kind of database. The order of columns is ignored.

## Data
where: Right-click a table > Compare Data

Rows are matched by the primary key. New rows are green, deleted ones gray, and changed cells show both values. As with
[edits](editing#submit), you can look at the SQL before you submit it.

![The rows that differ, with the old and new values](compare-data)

A condition limits the comparison to the rows that matter. It lists up to 10,000 differences.

## Results
where: Right-click a tab of a result > Compare With

Compares the loaded rows of two queries, also from different data sources.

## Texts
menu: Edit > Compare With

Compares a console or file with another one, or with the clipboard. The arrows take over single lines.

![A console and the clipboard](compare-texts)
