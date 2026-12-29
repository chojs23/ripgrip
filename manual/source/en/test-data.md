# Test data
Fills a table with made-up rows that fit its types and rules.

where: Right-click a table > Generate Test Data
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

![Values for each column of a table](test-data)

ripgrip guesses from the name of a column what belongs there: names, emails, cities, dates. Change the guess where it is wrong, and
set how many values should be NULL. The names can be English or Korean.

Foreign keys point to rows that exist, so fill the customers before the orders. Unique columns stay unique.

: Up to 1,000,000 rows at once, in one transaction. Complicated `CHECK` rules and triggers can refuse the rows. Then none are added.
