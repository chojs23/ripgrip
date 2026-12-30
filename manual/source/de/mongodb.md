# MongoDB

## Collections

Eine Collection öffnet sich als Tabelle. In den beiden Feldern darüber geben Sie einen Filter und eine Sortierung in der Syntax von `find` und `sort` ein. Sie können Zellen bearbeiten, Felder hinzufügen und entfernen und die Änderungen wie bei einer [Tabelle](editing) übernehmen. Objekte und Arrays öffnen sich im Wert-Panel.

![Eine Collection mit Filter und Sortierung](mongodb)

: MongoDB unterstützt Transaktionen nur bei Replica Sets. Auf anderen Servern speichert ripgrip die Änderungen einzeln nacheinander.

## Konsole

Sie können Aufrufe der Mongo-Shell wie `db.orders.find({status: "new"}).sort({total: -1})` und Befehle wie `show collections` und `use store` ausführen. Variablen und Schleifen in JavaScript unterstützt ripgrip nicht.

![Eine Aggregation und ihr Ergebnis](mongodb-console)

## Import und Export

JSON-Dateien verwenden das Format von `mongoexport`, sodass Datumsangaben und IDs ihren Typ behalten.
