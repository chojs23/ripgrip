# Datenbank-Explorer

Der Explorer zeigt die Tabellen, Spalten, Schlüssel, Indizes und Routinen jeder Datenquelle als Baum an.

![Eine Tabelle mit ihren Spalten im Explorer](explorer)

## Objekte öffnen
key: explorer

Doppelklicken Sie auf eine Tabelle oder drücken Sie {=enter}, um ihre Daten zu öffnen. {=shift-enter} öffnet sie neben dem aktuellen Tab. {explorer.ddl} zeigt das SQL, das die Tabelle erstellt.

Alle weiteren Befehle finden Sie im Kontextmenü.

![Das Kontextmenü einer Tabelle](table-menu)

**Neue Anweisung** erstellt eine `SELECT`-, `INSERT`- oder `UPDATE`-Anweisung mit allen Spalten. Sie können Tabellen und Spalten auch in eine Konsole ziehen, um ihre Namen einzufügen.

## Explorer filtern
key: explorer.filter

Drücken Sie {explorer.filter} und geben Sie einen Teil des Namens ein. Der Baum enthält dann nur noch die passenden Einträge.

![Filter mit dem Text „cust“](explorer-filter)

Wenn Sie tippen, während der Baum den Fokus hat, springt die Auswahl zum nächsten passenden Eintrag, ohne den Baum zu filtern.

## Datenbanken und Schemas auswählen
where: Rechtsklick > Schemas auswählen

Die Angabe neben einer Datenbank, zum Beispiel „3 von 6“, zeigt, wie viele ihrer Schemas der Baum enthält. Klicken Sie darauf, um die Schemas auszuwählen. Systemschemas wie `pg_catalog`, `mysql` und `sys` stehen in der Liste, fehlen aber im Baum, solange Sie sie nicht auswählen.

![Liste der Schemas einer Datenbank](schemas)

[Gehe zu](search#go-to) findet nur ausgewählte Schemas. Die Vervollständigung schlägt auch die anderen vor.

## Ansichtsoptionen

Klicken Sie auf das Augensymbol, um Ordner für Tabellen und Spalten, leere Ordner, Typen und Kommentare ein- oder auszublenden. Dort können Sie auch die Spalten nach Namen sortieren.

## Struktur aktualisieren
key: reload

ripgrip lädt die Struktur einmal und aktualisiert sie, wenn Sie in ripgrip etwas daran ändern. Hat jemand die Struktur außerhalb von ripgrip geändert, klicken Sie in den Explorer und drücken Sie {reload}.
