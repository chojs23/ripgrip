# Datenbank-Explorer

Im Explorer werden die Tabellen, Spalten, Schlüssel, Indizes, Trigger, Routinen und weiteren Objekte Ihrer Datenquellen in einer Baumstruktur angezeigt.

![Eine Tabelle mit ihren Spalten im Explorer](explorer)

## Objekte öffnen
key: explorer

Um die Daten einer Tabelle anzuzeigen, doppelklicken Sie auf die Tabelle oder drücken Sie {=enter}. Wenn Sie die Tabelle neben dem aktuellen Tab öffnen möchten, drücken Sie {=shift-enter}. Mit {explorer.ddl} zeigen Sie das SQL an, mit dem die Tabelle erstellt wird (DDL).

Weitere Befehle für eine Tabelle finden Sie im Kontextmenü. Klicken Sie dazu mit der rechten Maustaste auf die Tabelle.

![Das Kontextmenü einer Tabelle](table-menu)

Mit **Neue Anweisung** können Sie eine `SELECT`-, `INSERT`- oder `UPDATE`-Anweisung erstellen, die alle Spalten enthält. Wenn Sie eine Tabelle oder Spalte in eine Konsole ziehen, wird ihr Name eingefügt. Um den Namen einer Tabelle mit ihrem Schema zu kopieren, drücken Sie {explorer.copy-full-name}.

## Explorer filtern
key: explorer.filter

Drücken Sie {explorer.filter} und geben Sie einen Teil des Namens oder nur einige Buchstaben daraus ein. Mit `cstm` finden Sie zum Beispiel `customers`.

![Filter mit dem Text „cust“](explorer-filter)

Sie können ein Element auch suchen, ohne die Baumstruktur zu filtern. Klicken Sie in die Baumstruktur und geben Sie einen Namen ein. Daraufhin wird das nächste passende Element ausgewählt.

## Datenbanken und Schemas auswählen
where: Rechtsklick > Schemas auswählen

Klicken Sie auf die Zahl neben dem Namen einer Datenbank und wählen Sie die gewünschten Schemas aus.

![Liste der Schemas einer Datenbank](schemas)

Systemschemas wie `pg_catalog`, `mysql` und `sys` sind standardmäßig ausgeblendet. Bei Bedarf können Sie sie in der Liste auswählen.

Um Schemas nach Namen auszuwählen, geben Sie auf der Seite [Optionen](data-sources#options) der Datenquelle unter **Schemas** ein Muster wie `app_*, public` ein.

Ausgeblendete Schemas werden nicht geladen. Ihre Tabellen erscheinen daher nicht unter [Gehe zu](search#go-to). Bei der Vervollständigung werden sie nur in einer Konsole vorgeschlagen, die das Schema verwendet.

## Ansichtsoptionen

Klicken Sie auf das Augensymbol, um die folgenden Optionen zu ändern:

- Tabellen und Spalten in Ordnern gruppieren
- Leere Ordner anzeigen
- Typen und Kommentare anzeigen
- Spalten nach Namen sortieren

## Struktur aktualisieren
key: reload

Die Struktur einer Datenbank wird geladen, wenn Sie zum ersten Mal eine Verbindung zu ihr herstellen. Ändern Sie die Struktur in ripgrip, wird auch der Explorer aktualisiert. Wurde die Struktur in einem anderen Programm geändert, klicken Sie in den Explorer und drücken Sie {reload}, um ihn zu aktualisieren. Um ein einzelnes Schema oder eine einzelne Tabelle zu aktualisieren, klicken Sie mit der rechten Maustaste darauf und wählen Sie **Aktualisieren** aus.

Wenn neben einem Schema **nur Namen** angezeigt wird, werden die Spalten Tabelle für Tabelle geladen. Um alle zu laden, klicken Sie mit der rechten Maustaste auf das Schema und wählen Sie **Alle Spalten laden** aus.
