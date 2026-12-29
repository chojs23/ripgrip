# Charts, maps and summaries
Three ways to see what is in a table without writing a query.

## Chart
where: Button with bars, above a table or result

Choose the columns for X and Y. Rows with the same X are combined by their sum, average or number, and dates by day, week, month or
year. **Split by** draws a line for each value of another column.

![Orders as a line for each status](chart)

There are bars, lines and points. For a histogram, choose **Ranges (histogram)** for X.

The button on the right saves the chart as PNG or SVG, or copies it for a mail or a document.

: The chart shows the loaded rows, not the whole table. Up to 8 lines, and the rest becomes “Others”. Copying doesn't work on Linux.

## Map
where: Button with a map, above a table or result

The button is there if a table has places: geometry of PostGIS or MySQL, GeoJSON, WKT, or two columns with latitude and longitude. Click a point to
select its row.

![Nine stores on the map](map)

The map has coasts, borders and cities, but no streets. It is part of ripgrip, so nothing is loaded from the internet.

## Column summary
where: Right-click a column name > Column Summary

How many values are missing, how many are different, the smallest, the largest, and how they are spread. For texts, there are the
most frequent values. Click one to filter by it.

![The summary of a column with numbers](summary)

: For a table, the server reads up to 1,000,000 rows. **Read All Rows** reads the rest.
