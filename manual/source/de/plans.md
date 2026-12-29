# Ausführungspläne
Ein Plan zeigt, wie der Server die Zeilen einer Abfrage zusammensucht und warum das so lange dauert.

## Plan anzeigen
menu: Ausführen > Ausführungsplan anzeigen
key: explain

Der Plan der Anweisung am Cursor erscheint als Baum. Die Abfrage selbst läuft dabei nicht, alle Zahlen sind also Schätzungen.

![Der Plan einer Abfrage in SQLite](plan)

Lesen Sie ihn von innen nach außen: Die am tiefsten eingerückten Zeilen laufen zuerst. Bei den meisten Servern stehen auch Kosten und Zeilenzahl jedes Schritts dabei. Ein Schritt, der den Großteil der Zeit braucht, fällt durch seinen Anteil auf.

## Abfrage messen

Der Pfeil neben dem Knopf für Pläne enthält **Ausführen und messen, dann zurückrollen**. Damit läuft die Anweisung wirklich, mit echten Zeiten und Zeilenzahlen, und wird danach zurückgerollt. Das geht auch mit `UPDATE` und `DELETE`.

for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

: Nummern, die eine Sequenz vergeben hat, kommen durch das Rollback nicht zurück. Auch was eine Funktion außerhalb der Datenbank tut, bleibt bestehen.
