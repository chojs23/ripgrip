# Glossary
Words that this manual and ripgrip use.

Attached folder
: A folder of your computer that is shown in the panel [Files](files#folders).

Console
: A text with SQL that belongs to a data source and is saved by itself. See [Query console](console).

Data source
: A saved connection to a database. See [Data sources](data-sources).

DDL
: The SQL that creates a table, view or other object. DDL stands for data definition language.

Dialect
: The kind of SQL that a database speaks. ripgrip chooses it by the data source.

Joined data source
: A data source that reads from several others [in one query](data-sources#joined).

Lock
: What a session holds on a table or row so that others don't change it at the same time. See [Locks](status#locks).

MCP
: Model Context Protocol, the way in which AI tools use other programs. See [MCP server](mcp).

Parameter
: A gap in a query, such as `:name`, that ripgrip asks for [when it runs](console#parameters).

Pending changes
: Edits in a table that you have not [submitted](editing#submit) yet.

Plan
: The steps that a server takes to answer a query. See [Query plans](plans).

Schema
: A named group of tables in a database. In MySQL, schema and database are the same.

Session
: One connection to the server, with its own settings, temporary tables and transaction.

Statement
: One complete command in SQL, up to its semicolon.

Submit
: To write all pending changes to the database.

Template
: A piece of SQL with gaps that you insert by [a short name](editor#templates).

Transaction
: Several statements that take effect together or not at all.

Virtual foreign key
: A link between two tables that [only ripgrip knows](tables#follow).
