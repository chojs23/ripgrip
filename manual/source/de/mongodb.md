# MongoDB

## Collections

Eine Collection wird als Tabelle angezeigt. In den beiden Feldern darüber geben Sie einen Filter und eine Sortierung in der Syntax von `find` und `sort` ein. Sie können Zellen bearbeiten, Felder hinzufügen und entfernen und die Änderungen wie bei einer [Tabelle](editing) übernehmen. Objekte und Arrays werden im Wert-Panel geöffnet.

![Eine Collection mit Filter und Sortierung](mongodb)

: MongoDB unterstützt Transaktionen nur bei Replica Sets. Auf anderen Servern werden die Änderungen einzeln nacheinander gespeichert.

## Konsole

Sie können Aufrufe der Mongo-Shell wie `db.orders.find({status: "new"}).sort({total: -1})` und Befehle wie `show collections` und `use store` ausführen. Variablen und Schleifen in JavaScript werden nicht unterstützt.

![Eine Aggregation und ihr Ergebnis](mongodb-console)

## Import und Export

JSON-Dateien verwenden das Format von `mongoexport`, sodass die Typen von Datumsangaben und IDs erhalten bleiben.
