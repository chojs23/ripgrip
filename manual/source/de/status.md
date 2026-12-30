# Serverstatus

## Übersicht
where: Rechtsklick auf eine Datenquelle > Status anzeigen

ripgrip aktualisiert den Status alle 5 Sekunden. Klicken Sie auf das Uhrsymbol, um das auszuschalten.

![Der Status eines PostgreSQL-Servers](status)

| Datenbank | Inhalt |
| --- | --- |
| PostgreSQL, CockroachDB, Redshift, MySQL, MariaDB, SQL Server | Sitzungen, Sperren, langsamste Anweisungen |
| Redis | Speicher, Clients, langsame Befehle |
| MongoDB | Laufende Operationen |
| SQLite | Dateigröße und Einstellungen |
| DynamoDB | Tabellen, Indizes und Kapazität |

## Abfrage stoppen oder Sitzung trennen

Wählen Sie die Sitzung aus. Mit der ersten Schaltfläche rechts stoppen Sie die Abfrage, mit der zweiten trennen Sie die Verbindung. ripgrip zeigt vorher die Sitzung an und fragt nach.

: Bei einer schreibgeschützten Datenquelle können Sie das nicht. Bei SQL Server können Sie nur die Verbindung trennen.

## Sperren

Die Liste zeigt die Sitzungen, die auf eine Sperre warten, und die Sitzungen, die diese Sperre halten. Im Bild wartet die zweite Sitzung auf die erste und die dritte Sitzung auf die zweite.

![Wartende Sitzungen und die Sitzungen, auf die sie warten](locks)
