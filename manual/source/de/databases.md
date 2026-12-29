# Unterstützte Datenbanken
Was mit welcher Datenbank geht.

Daten ansehen, abfragen, bearbeiten, als Diagramm zeigen und exportieren können Sie mit allen Datenbanken. [MongoDB](mongodb), [Redis](redis) und [DynamoDB](dynamodb) haben eigene Seiten. Für die übrigen gilt:

| | PostgreSQL | CockroachDB | Redshift | MySQL, MariaDB | SQLite | SQL Server |
| --- | --- | --- | --- | --- | --- | --- |
| [Ausgeführte Änderungen zurücknehmen](safe-changes#undo) | ja | ja | | ja | ja | ja |
| [Gemessene Pläne](plans#measure) | ja | ja | | ja | | ja |
| [Debugger](debugger) | ja | | | | | |
| [Tabellen im Dialog ändern](schemas) | ja | ja | teilweise | ja | ja | ja |
| [ER-Diagramme](diagrams) | ja | ja | ja | ja | ja | ja |
| [Struktur vergleichen](compare#structure) | ja | ja | | ja | ja | ja |
| [Dumps](import-export#dumps) | ja | ja | | ja | ja | ja |
| [Testdaten](test-data) | ja | ja | | ja | ja | ja |
| [In Daten suchen](search#in-data) | ja | ja | ja | ja | ja | ja |
| [Datenbank prüfen](check) | ja | ja | | ja | ja | ja |
| [Benutzer und Berechtigungen](permissions) | ja | ja | | ja | | ja |
| [Sperren](status#locks) | ja | ja | ja | ja | | ja |
| [Verbundene Datenquellen](data-sources#joined) | ja | ja | ja | ja | ja | ja |

## Versionen

ripgrip wird mit PostgreSQL 17, CockroachDB 25.4, MySQL 8.4, MariaDB 10.6 und 11.8, SQL Server 2022, MongoDB 8, Redis 5 bis 8 und DynamoDB Local getestet.

## Redshift

Die Unterstützung für Redshift ist nach der Dokumentation geschrieben. Mit einem echten Cluster wurde sie noch nicht ausprobiert.

## Anmeldung

Bei allen Datenbanken gehen Benutzer und Passwort, ein Zertifikat, wo der Server es unterstützt, und SSH. Nicht unterstützt werden die Anmeldung über Windows oder Kerberos, Microsoft Entra sowie IAM für RDS und Redshift.
