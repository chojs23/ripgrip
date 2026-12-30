# Unterstützte Datenbanken

Daten können Sie bei allen unterstützten Datenbanken anzeigen, abfragen, bearbeiten, als Diagramm darstellen und exportieren. Die Tabelle zeigt, für welche Datenbanken die übrigen Funktionen verfügbar sind. [MongoDB](mongodb), [Redis](redis) und [DynamoDB](dynamodb) haben eigene Seiten.

| | PostgreSQL | CockroachDB | Redshift | MySQL, MariaDB | SQLite | SQL Server |
| --- | --- | --- | --- | --- | --- | --- |
| [Ausgeführte Änderungen zurücknehmen](safe-changes#undo) | ja | ja | | ja | ja | ja |
| [Gemessene Ausführungspläne](plans#measure) | ja | ja | | ja | | ja |
| [Debugger](debugger) | ja | | | | | |
| [Tabellen im Dialog ändern](schemas) | ja | ja | teilweise | ja | ja | ja |
| [ER-Diagramme](diagrams) | ja | ja | ja | ja | ja | ja |
| [Struktur vergleichen](compare#structure) | ja | ja | | ja | ja | ja |
| [Dumps](import-export#dumps) | ja | ja | | ja | ja | ja |
| [Testdaten](test-data) | ja | ja | | ja | ja | ja |
| [In Daten suchen](search#in-data) | ja | ja | ja | ja | ja | ja |
| [Datenbankprüfung](check) | ja | ja | | ja | ja | ja |
| [Benutzer und Berechtigungen](permissions) | ja | ja | | ja | | ja |
| [Sperren](status#locks) | ja | ja | ja | ja | | ja |
| [Verbundene Datenquellen](data-sources#joined) | ja | ja | ja | ja | ja | ja |

## Getestete Versionen

Wir testen ripgrip mit PostgreSQL 17, CockroachDB 25.4, MySQL 8.4, MariaDB 10.6 und 11.8, SQL Server 2022, MongoDB 8, Redis 5 bis 8 und DynamoDB Local.

Die Unterstützung für Redshift haben wir nach der Redshift-Dokumentation entwickelt und noch nicht mit einem echten Cluster getestet.

## Authentifizierung

Sie können sich mit Benutzer und Passwort anmelden oder, wenn der Server es unterstützt, mit einem Zertifikat. SSH funktioniert mit allen Datenbanken. Die Anmeldung über Windows, Kerberos oder Microsoft Entra sowie IAM für RDS und Redshift unterstützt ripgrip nicht.
