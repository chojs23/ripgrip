# Datenbank-Explorer

Der Explorer zeigt die Tabellen, Spalten, Schlüssel, Indizes und Routinen jeder Datenquelle in einer Baumstruktur an.

![Eine Tabelle mit ihren Spalten im Explorer](explorer)

## Objekte öffnen
key: explorer

Um die Daten einer Tabelle zu öffnen, doppelklicken Sie auf die Tabelle oder drücken Sie {=enter}. Mit {=shift-enter} wird sie neben dem aktuellen Tab geöffnet. {explorer.ddl} zeigt das SQL an, mit dem die Tabelle erstellt wird.

Alle weiteren Befehle finden Sie im Kontextmenü.

![Das Kontextmenü einer Tabelle](table-menu)

**Neue Anweisung** erstellt eine `SELECT`-, `INSERT`- oder `UPDATE`-Anweisung mit allen Spalten. Sie können Tabellen und Spalten auch in eine Konsole ziehen, um ihre Namen einzufügen.

## Explorer filtern
key: explorer.filter

Drücken Sie {explorer.filter} und geben Sie einen Teil des Namens ein. Der Baum enthält dann nur noch die passenden Einträge.

![Filter mit dem Text „cust“](explorer-filter)

Wenn Sie Text eingeben, während der Baum den Fokus hat, wird der nächste passende Eintrag ausgewählt. Der Baum wird dabei nicht gefiltert.

## Datenbanken und Schemas auswählen
where: Rechtsklick > Schemas auswählen

Neben jeder Datenbank wird angegeben, wie viele ihrer Schemas angezeigt werden, zum Beispiel „3 von 6“. Klicken Sie auf diese Angabe, um die Schemas auszuwählen. Systemschemas wie `pg_catalog`, `mysql` und `sys` sind in der Liste enthalten, werden aber standardmäßig nicht angezeigt.

![Liste der Schemas einer Datenbank](schemas)

Schemas, die nicht angezeigt werden, fehlen auch in [Gehe zu](search#go-to). Die Vervollständigung berücksichtigt sie weiterhin.

## Ansichtsoptionen

Klicken Sie auf das Augensymbol, um Ordner für Tabellen und Spalten, leere Ordner, Typen und Kommentare ein- oder auszublenden. Dort können Sie auch die Spalten nach Namen sortieren.

## Struktur aktualisieren
key: reload

ripgrip lädt die Struktur einmal und aktualisiert sie, wenn Sie in ripgrip etwas daran ändern. Um Änderungen zu laden, die außerhalb von ripgrip vorgenommen wurden, klicken Sie in den Explorer und drücken Sie {reload}.
