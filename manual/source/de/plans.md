# Ausführungspläne

## Plan anzeigen
menu: Ausführen > Ausführungsplan anzeigen
key: explain

Der Plan der Anweisung am Cursor wird als Baum angezeigt. Die Abfrage wird dabei nicht ausgeführt, daher sind alle Zahlen Schätzwerte.

![Der Plan einer Abfrage in SQLite](plan)

Die Schritte auf der tiefsten Ebene werden zuerst ausgeführt. Bei den meisten Datenbanken enthält der Baum für jeden Schritt auch die Kosten, die Anzahl der Zeilen und den Anteil am Gesamtaufwand.

## Abfrage messen
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

Klicken Sie auf den Pfeil neben der Schaltfläche für den Ausführungsplan und wählen Sie **Ausführen und messen, dann zurückrollen**. ripgrip führt die Anweisung aus, misst die tatsächlichen Zeilenzahlen und Zeiten und rollt die Anweisung anschließend zurück. Das ist auch bei `UPDATE` und `DELETE` möglich.

: Sequenzwerte werden durch ein Rollback nicht zurückgegeben. Auch Aktionen, die eine Funktion außerhalb der Datenbank ausgeführt hat, werden nicht rückgängig gemacht.
