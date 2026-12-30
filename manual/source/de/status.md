# Serverstatus

## Übersicht
where: Rechtsklick auf eine Datenquelle > Status anzeigen

Im Serverstatus sehen Sie die Aktivität und die Auslastung eines Servers. Welche Informationen angezeigt werden, hängt von der Datenbank ab.

![Der Status eines PostgreSQL-Servers](status)

| Datenbank | Inhalt |
| --- | --- |
| PostgreSQL, CockroachDB, Redshift, MySQL, MariaDB, SQL Server | Sitzungen, Sperren, langsamste Anweisungen |
| Redis | Speicher, Clients, langsame Befehle |
| MongoDB | Laufende Operationen |
| SQLite | Dateigröße und Einstellungen |
| DynamoDB | Tabellen, Indizes und Kapazität |

Der Status wird alle 5 Sekunden aktualisiert. Um die automatische Aktualisierung auszuschalten, klicken Sie auf das Uhrsymbol.

## Abfrage stoppen oder Sitzung trennen

Sie können eine laufende Abfrage stoppen oder die Verbindung einer Sitzung trennen. Wählen Sie dazu die Sitzung aus und klicken Sie rechts auf eine der Schaltflächen. Mit der ersten Schaltfläche wird die Abfrage gestoppt, mit der zweiten die Verbindung getrennt. Zuvor wird ein Bestätigungsfenster mit Informationen zur Sitzung angezeigt.

: Bei schreibgeschützten Datenquellen sind diese Befehle nicht verfügbar. Bei SQL Server können Sie nur die Verbindung trennen.

## Sperren

Sie können prüfen, ob Sitzungen auf andere Sitzungen warten. In der Liste werden die Sitzungen angezeigt, die auf eine Sperre warten, sowie die Sitzungen, die diese Sperre halten.

![Wartende Sitzungen und die Sitzungen, auf die sie warten](locks)

In diesem Beispiel wartet die zweite Sitzung auf die erste und die dritte Sitzung auf die zweite.
