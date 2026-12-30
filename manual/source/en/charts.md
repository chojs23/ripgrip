# Charts, maps and column summary

## Chart
where: Button with bars, above a table or result

You can display a table or a query result as a chart. Select the columns for the X and Y axes to create the chart.

- Rows with the same X value can be combined as a sum, average or count.
- Dates can be grouped by day, week, month or year.
- If you select a column in **Split by**, a separate line is displayed for each value of the column.

![Orders as a line for each status](chart)

You can choose between bars, lines and points. For a histogram, select **Ranges (histogram)** for the X axis.

Click the button on the right to save the chart as a PNG or SVG file, or to copy it to the clipboard.

: Charts only include the rows that are loaded. Up to 8 lines are displayed, and the remaining values are combined as “Others”. On Linux, charts cannot be copied to the clipboard.

## Map
where: Button with a map, above a table or result

Tables and results that contain locations can be displayed on a map. The map button is only available for the following kinds of locations:

- PostGIS and MySQL geometry
- GeoJSON and WKT
- Columns with latitude and longitude

Click a point on the map to select its row.

![Nine stores on the map](map)

The map shows coastlines, borders and cities, but no streets. You can use it without an internet connection.

## Column summary
where: Right-click a column name > Column Summary

You can view a summary of the values in a column. It includes the number of empty and distinct values, the minimum, the maximum and the distribution. For text columns, the most frequent values are also listed. Click a value to view only the rows with this value.

![The summary of a column with numbers](summary)

: Up to 1,000,000 rows of a table are read. To include the remaining rows, click **Read All Rows**.
