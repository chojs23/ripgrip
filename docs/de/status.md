# Serverstatus

## Übersicht
where: Rechtsklick auf eine Datenquelle > Status anzeigen

Im Serverstatus sehen Sie die Aktivität und die Auslastung eines Servers.

![Der Status eines PostgreSQL-Servers](status)

| Datenbank | Inhalt |
| --- | --- |
| PostgreSQL, CockroachDB, Redshift, MySQL, MariaDB, SQL Server, Oracle | Sitzungen, Sperren, langsamste Anweisungen |
| Redis | Speicher, Clients, langsame Befehle |
| ClickHouse | Laufende Abfragen, Mutationen, langsamste Anweisungen |
| MongoDB | Laufende Operationen |
| SQLite, DuckDB | Dateigröße und Einstellungen |
| DynamoDB | Tabellen, Indizes und Kapazität |

Der Status wird alle 5 Sekunden aktualisiert. Um die automatische Aktualisierung auszuschalten, klicken Sie auf das Uhrsymbol.

## Abfrage stoppen oder Sitzung trennen

Sie können eine laufende Abfrage stoppen oder die Verbindung einer Sitzung trennen. Wählen Sie dazu die Sitzung aus und klicken Sie rechts auf eine der Schaltflächen. Mit der ersten Schaltfläche wird die Abfrage gestoppt, mit der zweiten die Verbindung getrennt.

: Bei schreibgeschützten Datenquellen sind diese Befehle nicht verfügbar. Bei SQL Server können Sie nur die Verbindung trennen. Bei ClickHouse können Sie nur die Abfrage stoppen.

## Sperren

In der Liste werden die Sitzungen angezeigt, die auf eine Sperre warten, sowie die Sitzungen, die diese Sperre halten.

![Wartende Sitzungen und die Sitzungen, auf die sie warten](locks)
