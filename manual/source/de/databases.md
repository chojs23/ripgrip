# Unterstützte Datenbanken

Bei allen unterstützten Datenbanken können Sie Daten anzeigen und bearbeiten, Abfragen ausführen, Diagramme erstellen und Daten exportieren. Welche weiteren Funktionen verfügbar sind, hängt von der Datenbank ab und ist in der folgenden Tabelle aufgeführt. Informationen zu [MongoDB](mongodb), [Redis](redis) und [DynamoDB](dynamodb) finden Sie auf den jeweiligen Seiten.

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

ripgrip wird mit PostgreSQL 17, CockroachDB 25.4, MySQL 8.4, MariaDB 10.6 und 11.8, SQL Server 2022, MongoDB 8, Redis 5 bis 8 und DynamoDB Local getestet.

Die Unterstützung für Redshift basiert auf der Redshift-Dokumentation. Mit einem echten Cluster wurde sie noch nicht getestet.

## Authentifizierung

Sie können sich mit Benutzername und Passwort anmelden. Wenn der Server es unterstützt, können Sie auch ein Zertifikat verwenden. Verbindungen über SSH sind für alle Datenbanken verfügbar.

Die folgenden Authentifizierungsmethoden werden nicht unterstützt:

- Windows-Authentifizierung
- Kerberos
- Microsoft Entra
- IAM-Authentifizierung für RDS und Redshift
