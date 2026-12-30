# MongoDB

## Collections

Collections werden als Tabellen angezeigt. In den beiden Feldern oben können Sie eine Bedingung und eine Sortierung in der Syntax von `find` und `sort` eingeben.

Sie können Zellen bearbeiten sowie Felder hinzufügen und entfernen. Änderungen übernehmen Sie auf die gleiche Weise wie in [Tabellen](editing). Objekte und Arrays werden im Wert-Panel geöffnet.

![Eine Collection mit Filter und Sortierung](mongodb)

: In MongoDB sind Transaktionen nur bei Replica Sets verfügbar. Auf anderen Servern werden Änderungen einzeln nacheinander gespeichert.

## Konsole

In einer Konsole können Sie Befehle der Mongo-Shell ausführen, zum Beispiel:

- `db.orders.find({status: "new"}).sort({total: -1})`
- `show collections`
- `use store`

Variablen und Schleifen in JavaScript werden nicht unterstützt.

![Eine Aggregation und ihr Ergebnis](mongodb-console)

## Import und Export

Für JSON-Dateien wird das gleiche Format wie bei `mongoexport` verwendet. Dadurch bleiben die Typen von Datumsangaben und IDs erhalten.
