# Test data

where: Right-click a table > Generate Test Data
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

You can fill a table with generated rows that match its column types and constraints.

![Values for each column of a table](test-data)

ripgrip chooses the kind of value from the column name, for example names, emails, cities or dates. You can change it for
each column and set the percentage of NULL values. Names can be English or Korean.

Foreign keys use values from existing rows, so fill the referenced table first. ripgrip does not repeat values in unique columns.

: You can add up to 1,000,000 rows in one transaction. If a `CHECK` constraint or a trigger rejects a row, ripgrip adds no rows.
