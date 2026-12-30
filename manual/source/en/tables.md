# Tables

Double-click a table in the explorer to open it. Each page shows 500 rows.

## Filter and sort #filter

Enter an SQL condition in the `WHERE` field. ripgrip completes the names of columns and functions. The clock button shows
the last 20 conditions for this table.

![The WHERE field, with suggestions](table-filter)

Click a column name to sort by the column, and click it again to reverse the order. To sort by several columns, hold
{=shift} and click the next column.

You can also filter with the context menu:

- To show only rows with the same value, right-click a cell and choose **Filter by**.
- To choose from a list of values, right-click a column name and choose **Filter…**.

![The values of a column, with the number of rows](table-values)

Query results have a filter field too, but it searches only the loaded rows.

## Pages

Use the arrows at the top left to change the page. Click the number of rows to count all rows. You can change the number of
rows per page in **Settings** > **Data**.

## Follow foreign keys #follow
key: data.follow data.peek

{data.peek} shows the row that a foreign key refers to below the cell. {data.follow} opens the row in its table. This also
works in the other direction, for example from a customer to the orders of the customer.

![The customer of an order, below the cell](table-peek)

If the database has no foreign keys, right-click the table in the explorer and choose **Add Virtual Foreign Key…**. Virtual
foreign keys are saved only in ripgrip. Completion and diagrams use them too.

## Value panel and record view #panels

You can open two panels with the buttons at the top right. **Show Value Panel** shows the full value of the selected cell.
JSON is formatted, and images are displayed. **Show Record** shows the selected row vertically.

![The record of the second row](table-record)

**Transpose** swaps the rows and columns of the table.

## Columns

Drag a column name to move the column. Drag its edge to change the width, or double-click the edge to fit the width to the
content. To pin or hide a column, right-click its name. These settings are saved for each table.

## Row colors #colors

Right-click a cell and choose **Row Color** to color all rows with the same value.

![Orders with a color for each status, and four selected cells](table-colors)

To color numbers by size, click the eye button and choose **Color Numbers by Size**.

## Totals

When you select several cells, the toolbar shows their count, sum, average, minimum and maximum.

## Reload
key: reload

To reload the table regularly, click the eye button and choose an interval in **Refresh Automatically**. The table is not
reloaded while it has changes that you have not submitted.
