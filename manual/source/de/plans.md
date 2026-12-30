# Ausführungspläne

## Plan anzeigen
menu: Ausführen > Ausführungsplan anzeigen
key: explain

Der Befehl zeigt den Plan der Anweisung am Cursor als Baum an. Die Datenbank führt die Abfrage nicht aus, deshalb sind alle Zahlen Schätzwerte.

![Der Plan einer Abfrage in SQLite](plan)

Die Schritte auf der tiefsten Ebene laufen zuerst. Bei den meisten Datenbanken enthält der Baum für jeden Schritt auch die Kosten, die Anzahl der Zeilen und den Anteil am Gesamtaufwand.

## Abfrage messen
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

Klicken Sie auf den Pfeil neben der Schaltfläche für den Ausführungsplan und wählen Sie **Ausführen und messen, dann zurückrollen**. ripgrip führt die Anweisung aus, misst die tatsächlichen Zeilenzahlen und Zeiten und rollt die Anweisung zurück. Das funktioniert auch mit `UPDATE` und `DELETE`.

: Ein Rollback gibt keine Sequenzwerte zurück. Es macht auch nicht rückgängig, was eine Funktion außerhalb der Datenbank getan hat.
