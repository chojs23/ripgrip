# Tables
Double-click a table in the explorer to see its rows, 500 at a time.

## Filter and sort #filter

Type a condition behind `WHERE`, as you would in SQL. The field suggests columns and functions, and the clock has the last 20 conditions
of this table.

![The WHERE field, with suggestions](table-filter)

Click a column name to sort by it, once more for the other direction, and with {=shift} held for a second column.

Two more ways are often faster:

- Right-click a cell and choose **Filter by** for all rows with the same value.
- Right-click a column name and choose **Filter…** for a list of its values.

![The values of a column, with the number of rows](table-values)

Results of queries have a field for filtering too. It only looks at the loaded rows.

## Pages

The arrows at the top left go from page to page. Click the number of rows to count all of them. How many rows a page
has is in **Settings** > **Data**.

## Follow foreign keys #follow
key: data.follow data.peek

{data.peek} shows the row behind a foreign key without leaving the table. {data.follow} goes there. Both also work the other way,
from a customer to the orders.

![The customer of an order, below the cell](table-peek)

If the database has no foreign keys, add your own: right-click the table in the explorer and choose **Add Virtual Foreign Key…**. Only
ripgrip knows it, and completion and diagrams use it too.

## Long values and wide rows #panels

The two buttons at the top right open a panel beside the table. **Show Value Panel** has the whole text of a cell, with
JSON laid out in lines and pictures as pictures. **Show Record** has the row from top to bottom.

![The record of the second row](table-record)

**Transpose** turns the whole table on its side.

## Columns

Drag a column name to move it, drag its edge for the width, and double-click the edge to fit. The context menu of the name can
pin a column to the left or hide it. ripgrip remembers this for each table.

## Colors

Right-click a cell and choose **Row Color** to color all rows with this value, for example each status.

![Orders with a color for each status, and four selected cells](table-colors)

**Color Numbers by Size** in the menu of the eye makes a heat map of the numbers.

## Totals

Select several cells, and the toolbar shows how many they are, with their sum, average, smallest and largest
value.

## Reload
key: reload

**Refresh Automatically** in the menu of the eye does it every few seconds. It waits while you have changes that are not submitted.
