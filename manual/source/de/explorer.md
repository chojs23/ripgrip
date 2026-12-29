# Datenbank-Explorer
Der Baum links enthält alle Datenbanken mit Tabellen, Spalten, Schlüsseln, Indizes und Routinen.

![Eine Tabelle und ihre Spalten im Explorer](explorer)

## Objekte öffnen
key: explorer

Ein Doppelklick auf eine Tabelle oder {=enter} zeigt ihre Daten. {=shift-enter} öffnet sie neben dem aktuellen Tab. {explorer.ddl} zeigt das SQL, mit dem sie erstellt wird.

Alles andere steht im Kontextmenü, dort sehen Sie auch die Tastenkürzel.

![Das Kontextmenü einer Tabelle](table-menu)

**Neue Anweisung** beginnt ein `SELECT`, `INSERT` oder `UPDATE`, in dem alle Spalten schon stehen. Tabellen und Spalten lassen sich auch in eine Konsole ziehen. Sind mehrere ausgewählt, kommen sie als Liste an.

## Filtern
key: explorer.filter

{explorer.filter} springt in das Filterfeld. Der Baum zeigt dann nur noch Treffer und markiert die gefundenen Buchstaben.

![Der Filter mit dem Text „cust“](explorer-filter)

Oder Sie tippen los, während der Baum den Fokus hat. Dann springt nur die Auswahl zum nächsten Treffer.

## Datenbanken und Schemas auswählen
where: Rechtsklick > Schemas auswählen

Neben einer Datenbank steht, wie viele ihrer Schemas angezeigt werden, zum Beispiel „3 von 6“. Ein Klick darauf öffnet die Liste. Auch die Schemas des Systems wie `pg_catalog`, `mysql` oder `sys` stehen darin, sind aber nicht angekreuzt.

![Die Liste der Schemas einer Datenbank](schemas)

Was Sie hier ausblenden, fehlt auch in [Gehe zu](search#go-to). Die Vervollständigung kennt es weiterhin.

## Ansicht anpassen

Das Auge oben ändert, wie der Baum aussieht: Ordner für Tabellen und Spalten, leere Ordner, Typen und Kommentare, Spalten nach Namen sortiert.

## Aktualisieren
key: reload

ripgrip liest die Struktur einmal und bekommt eigene Änderungen selbst mit. Hat jemand anderes etwas geändert, drücken Sie {reload}, während der Explorer den Fokus hat.
