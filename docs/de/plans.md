# Ausführungspläne

Ein Ausführungsplan beschreibt, in welcher Reihenfolge und mit welchen Methoden die Datenbank eine Abfrage verarbeitet.

## Plan anzeigen
menu: Ausführen > Ausführungsplan anzeigen
key: explain

Der Plan der Anweisung am Cursor wird als Baumstruktur angezeigt. Die Abfrage selbst wird dabei nicht ausgeführt. Alle Zahlen sind daher Schätzwerte.

![Der Plan einer Abfrage in SQLite](plan)

Die innersten Schritte der Baumstruktur werden zuerst ausgeführt. Bei den meisten Datenbanken werden zu jedem Schritt auch die Kosten, die Anzahl der Zeilen und der Anteil am Gesamtaufwand angezeigt.

## Abfrage messen
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, DuckDB

Wenn Sie die tatsächliche Anzahl der Zeilen und die tatsächlichen Zeiten sehen möchten, klicken Sie auf den Pfeil neben der Schaltfläche für den Ausführungsplan und wählen Sie **Ausführen und messen, dann zurückrollen** aus.

: Sequenzwerte werden beim Zurückrollen nicht zurückgesetzt. Auch Aktionen, die eine Funktion außerhalb der Datenbank ausführt, werden nicht rückgängig gemacht.
