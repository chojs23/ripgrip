# Charts, maps and column summary

## Chart
where: Button with bars, above a table or result

Choose the columns for X and Y. ripgrip combines rows with the same X value as a sum, average or count. You can group dates by day, week, month or year. If you choose a column in **Split by**, the chart shows one line for each of its values.

![Orders as a line for each status](chart)

You can choose between bars, lines and points. For a histogram, set X to **Ranges (histogram)**.

With the button on the right, you can save the chart as PNG or SVG, or copy it to the clipboard.

: The chart shows only the loaded rows. It has up to 8 lines and combines the other values as “Others”. You cannot copy a chart on Linux.

## Map
where: Button with a map, above a table or result

The button appears if the table has a column with locations. ripgrip supports PostGIS and MySQL geometry, GeoJSON, WKT, and
latitude and longitude in two columns. Click a point to select its row.

![Nine stores on the map](map)

The map shows coastlines, borders and cities, but no streets. It works without an internet connection.

## Column summary
where: Right-click a column name > Column Summary

The summary shows the number of empty and distinct values, the minimum and maximum, and the distribution. For text columns, it
shows the most frequent values. Click a value to filter by it.

![The summary of a column with numbers](summary)

: For a table, ripgrip reads up to 1,000,000 rows. Click **Read All Rows** to read the remaining rows.
