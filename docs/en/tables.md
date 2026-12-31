# Tables

Double-click a table in the explorer to view its data. By default, 500 rows are displayed on each page.

## Filter and sort #filter

To view only certain rows, enter an SQL condition such as `status = 'paid'` in the `WHERE` field. Column and function names are suggested as you type. Click the clock button to see the last 20 conditions that you used for this table.

![The WHERE field, with suggestions](table-filter)

Click a column name to sort the rows in ascending order. Click it again to sort in descending order, and a third time to remove the sorting. To sort by several columns, hold {=shift} and click the next column.

You can also filter without typing a condition:

- To view only the rows with the same value, right-click a cell and select **Filter by**.
- To select values from a list, right-click a column name and select **Filter…**.

![The values of a column, with the number of rows](table-values)

Query results also have a filter field. This filter only applies to the rows that are already loaded.

## Pages

To go to another page, click the arrows at the bottom left. Click the number of rows to count all rows of the table, go to the last page or change the number of rows per page. To change the number for all tables, go to **Settings** > **Data**.

## Follow foreign keys #follow
key: data.follow data.peek

You can view the row that a foreign key refers to.

- Press {data.peek} to display the referenced row below the cell.
- Press {data.follow} to open the row in the referenced table.

This also works in the opposite direction. For example, you can view the orders of a customer from the row of the customer.

![The customer of an order, below the cell](table-peek)

If the database has no foreign keys, you can add virtual foreign keys. Right-click the table in the explorer and select **Add Virtual Foreign Key…**. Virtual foreign keys are only stored in ripgrip. They are also used in code completion and diagrams.

## Virtual columns and views #virtual
where: Right-click a table > Add Virtual Column

You can add a column whose values are calculated with an SQL expression, such as `price * amount`.

To save a query as a view, right-click a schema and select **Add Virtual View…**. Virtual columns and views are only stored in ripgrip.

## Value panel and record view #panels

Click the buttons at the bottom right to open the following panels:

- **Show Value Panel** displays the full value of the selected cell. JSON is formatted, and images are displayed as pictures.
- **Show Record** lists the columns of the selected row vertically.

![The record of the second row](table-record)

To swap the rows and columns of the whole table, select **Transpose**.

## Columns

You can change how columns are displayed. The changes are saved for each table.

- To change the order, drag a column name.
- To change the width, drag the edge of the column. Double-click the edge to fit the width to the content.
- To pin or hide a column, right-click its name.
- To search for columns in a wide table, or to show, hide and move several of them, press {data.columns}. You can also copy the names and types of the columns there.

## Row colors #colors

You can highlight rows that contain a certain value. Right-click a cell and select **Row Color** to apply a color to all rows with the same value.

![Orders with a color for each status, and four selected cells](table-colors)

To color numbers according to their size, click the eye button and select **Color Numbers by Size**.

## Totals

If you select several cells, their count, sum, average, minimum and maximum are displayed in the toolbar.

## Reload
key: reload

To reload a table at regular intervals, click the eye button and select an interval in **Refresh Automatically**. The table is not reloaded while it contains changes that you have not submitted.
