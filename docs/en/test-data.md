# Test data

where: Right-click a table > Generate Test Data
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, Oracle, SQLite, DuckDB, ClickHouse

You can add generated test data to a table. The data matches the types and constraints of the columns.

![Values for each column of a table](test-data)

The kind of value, for example a name, email, city or date, is selected automatically based on the column name. You can change the kind of value and the percentage of NULL values for each column. Names can be generated in English or Korean.

Foreign key columns are filled with values that exist in the referenced table. If the referenced table is empty, add data to it first. In unique columns, no value is repeated.

: You can add up to 1,000,000 rows at a time. All rows are added in a single transaction, so if a `CHECK` constraint or a trigger causes an error, no rows are added.
