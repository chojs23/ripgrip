# Datenbank-Explorer

Im Explorer werden die Tabellen, Spalten, Schlüssel, Indizes und Routinen Ihrer Datenquellen in einer Baumstruktur angezeigt.

![Eine Tabelle mit ihren Spalten im Explorer](explorer)

## Objekte öffnen
key: explorer

Um die Daten einer Tabelle anzuzeigen, doppelklicken Sie auf die Tabelle oder drücken Sie {=enter}. Wenn Sie die Tabelle neben dem aktuellen Tab öffnen möchten, drücken Sie {=shift-enter}. Mit {explorer.ddl} zeigen Sie das SQL an, mit dem die Tabelle erstellt wird (DDL).

Weitere Befehle für eine Tabelle finden Sie im Kontextmenü. Klicken Sie dazu mit der rechten Maustaste auf die Tabelle.

![Das Kontextmenü einer Tabelle](table-menu)

Mit **Neue Anweisung** können Sie eine `SELECT`-, `INSERT`- oder `UPDATE`-Anweisung erstellen, die alle Spalten enthält. Wenn Sie eine Tabelle oder Spalte in eine Konsole ziehen, wird ihr Name eingefügt.

## Explorer filtern
key: explorer.filter

Sie können die Baumstruktur nach Namen filtern, damit nur die benötigten Elemente angezeigt werden. Drücken Sie {explorer.filter} und geben Sie einen Teil des Namens ein.

![Filter mit dem Text „cust“](explorer-filter)

Sie können ein Element auch suchen, ohne die Baumstruktur zu filtern. Klicken Sie in die Baumstruktur und geben Sie einen Namen ein. Daraufhin wird das nächste passende Element ausgewählt.

## Datenbanken und Schemas auswählen
where: Rechtsklick > Schemas auswählen

Sie können festlegen, welche Schemas im Explorer angezeigt werden. Klicken Sie auf die Zahl neben dem Namen einer Datenbank und wählen Sie die gewünschten Schemas aus. „3 von 6“ bedeutet zum Beispiel, dass 3 der 6 Schemas angezeigt werden.

![Liste der Schemas einer Datenbank](schemas)

Systemschemas wie `pg_catalog`, `mysql` und `sys` sind standardmäßig ausgeblendet. Bei Bedarf können Sie sie in der Liste auswählen.

Ausgeblendete Schemas werden auch bei [Gehe zu](search#go-to) nicht berücksichtigt. Bei der Vervollständigung werden sie weiterhin vorgeschlagen.

## Ansichtsoptionen

Klicken Sie auf das Augensymbol, um die folgenden Optionen zu ändern:

- Tabellen und Spalten in Ordnern gruppieren
- Leere Ordner anzeigen
- Typen und Kommentare anzeigen
- Spalten nach Namen sortieren

## Struktur aktualisieren
key: reload

Die Struktur einer Datenbank wird geladen, wenn Sie zum ersten Mal eine Verbindung zu ihr herstellen. Ändern Sie die Struktur in ripgrip, wird auch der Explorer aktualisiert. Wurde die Struktur in einem anderen Programm geändert, klicken Sie in den Explorer und drücken Sie {reload}, um ihn zu aktualisieren.
