# MongoDB
Collections sehen aus wie Tabellen, und die Konsole versteht die Aufrufe der Mongo-Shell.

## Collections

Die Felder über den Dokumenten entsprechen `find` und `sort`, mit derselben Syntax. Sie können Zellen bearbeiten, Felder hinzufügen und entfernen und alles übernehmen wie bei einer [Tabelle](editing). Eine Zelle mit einem Objekt oder einer Liste öffnet sich im Wert-Panel.

![Eine Collection mit Filter und Sortierung](mongodb)

: Ohne Replica Set kennt MongoDB keine Transaktionen. Änderungen werden dann eine nach der anderen gespeichert.

## Konsole

Immer eine Aufrufkette auf einmal, zum Beispiel `db.orders.find({status: "new"}).sort({total: -1})`. Dazu `show collections`, `use store` und die anderen üblichen Befehle. Es ist keine JavaScript-Konsole, Variablen und Schleifen gibt es also nicht.

![Eine Aggregation und ihr Ergebnis](mongodb-console)

## Import und Export

JSON-Dateien sehen aus wie die von `mongoexport`. Datumswerte und IDs behalten so ihren Typ.
