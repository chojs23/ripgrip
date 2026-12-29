# Supported databases
What works with which database.

Browsing, queries, edits, charts and exports work with all databases. [MongoDB](mongodb), [Redis](redis) and [DynamoDB](dynamodb) have their own
pages. For the others:

| | PostgreSQL | CockroachDB | Redshift | MySQL, MariaDB | SQLite | SQL Server |
| --- | --- | --- | --- | --- | --- | --- |
| [Undo executed changes](safe-changes#undo) | yes | yes | | yes | yes | yes |
| [Measured plans](plans#measure) | yes | yes | | yes | | yes |
| [Debugger](debugger) | yes | | | | | |
| [Change tables in a dialog](schemas) | yes | yes | partly | yes | yes | yes |
| [Diagrams](diagrams) | yes | yes | yes | yes | yes | yes |
| [Compare structure](compare#structure) | yes | yes | | yes | yes | yes |
| [Dumps](import-export#dumps) | yes | yes | | yes | yes | yes |
| [Test data](test-data) | yes | yes | | yes | yes | yes |
| [Find in Data](search#in-data) | yes | yes | yes | yes | yes | yes |
| [Database check](check) | yes | yes | | yes | yes | yes |
| [Users and permissions](permissions) | yes | yes | | yes | | yes |
| [Locks](status#locks) | yes | yes | yes | yes | | yes |
| [Joined data sources](data-sources#joined) | yes | yes | yes | yes | yes | yes |

## Versions

ripgrip is tested with PostgreSQL 17, CockroachDB 25.4, MySQL 8.4, MariaDB 10.6 and 11.8, SQL Server 2022, MongoDB 8, Redis 5 to 8 and DynamoDB
Local.

## Redshift

The support for Redshift is written from its documentation. It has not been tried with a real cluster yet.

## Sign in #sign-in

All databases use a user and a password, a certificate where the server supports it, and SSH. Not supported are Windows and Kerberos logins, Microsoft Entra, and IAM for RDS and
Redshift.
