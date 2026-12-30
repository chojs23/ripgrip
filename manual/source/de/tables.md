# Tabellen

Um eine Tabelle zu öffnen, doppelklicken Sie im Explorer darauf. Jede Seite zeigt 500 Zeilen.

## Zeilen filtern und sortieren

Geben Sie im Feld `WHERE` eine SQL-Bedingung ein. ripgrip vervollständigt die Namen von Spalten und Funktionen. Über das Uhrsymbol öffnen Sie die letzten 20 Bedingungen für diese Tabelle.

![Das Feld „WHERE“ mit Vorschlägen](table-filter)

Klicken Sie auf einen Spaltennamen, um nach der Spalte zu sortieren. Ein erneuter Klick kehrt die Reihenfolge um. Um nach mehreren Spalten zu sortieren, halten Sie {=shift} gedrückt und klicken Sie auf die nächste.

Sie können auch über das Kontextmenü filtern:

- Um nur Zeilen mit demselben Wert anzuzeigen, klicken Sie mit der rechten Maustaste auf eine Zelle und wählen Sie **Filtern nach**.
- Um aus einer Liste von Werten auszuwählen, klicken Sie mit der rechten Maustaste auf einen Spaltennamen und wählen Sie **Filtern**.

![Die Werte einer Spalte mit der Anzahl der Zeilen](table-values)

Abfrageergebnisse haben ebenfalls ein Filterfeld, das jedoch nur die geladenen Zeilen durchsucht.

## Seiten

Mit den Pfeilen oben links wechseln Sie zwischen den Seiten. Klicken Sie auf die Anzahl der Zeilen, um alle Zeilen zu zählen. Wie viele Zeilen eine Seite enthält, können Sie unter **Einstellungen** > **Daten** ändern.

## Fremdschlüsseln folgen
key: data.follow data.peek

{data.peek} öffnet unter der Zelle die Zeile, auf die ein Fremdschlüssel verweist. {data.follow} öffnet sie in ihrer Tabelle. Beides funktioniert auch in der Gegenrichtung, zum Beispiel von einem Kunden zu seinen Bestellungen.

![Der Kunde einer Bestellung, unter der Zelle](table-peek)

Wenn die Datenbank keine Fremdschlüssel enthält, klicken Sie im Explorer mit der rechten Maustaste auf die Tabelle und wählen Sie **Virtueller Fremdschlüssel**. Virtuelle Fremdschlüssel speichert ripgrip selbst, ohne die Datenbank zu ändern. Auch die Vervollständigung und die ER-Diagramme verwenden sie.

## Wert-Panel und Datensatz

Die Schaltflächen oben rechts öffnen zwei Panels. **Wert-Panel anzeigen** zeigt den vollständigen Wert der ausgewählten Zelle, formatiert JSON und stellt Bilder dar. **Datensatz anzeigen** listet die Spalten der ausgewählten Zeile untereinander auf.

![Der Datensatz der zweiten Zeile](table-record)

**Transponieren** vertauscht die Zeilen und Spalten der Tabelle.

## Spalten

Ziehen Sie den Namen einer Spalte, um sie zu verschieben, oder ihren Rand, um die Breite zu ändern. Ein Doppelklick auf den Rand passt die Breite an den Inhalt an. Zum Anheften oder Ausblenden einer Spalte klicken Sie mit der rechten Maustaste auf ihren Namen. ripgrip speichert diese Einstellungen für jede Tabelle.

## Zeilenfarben

Klicken Sie mit der rechten Maustaste auf eine Zelle und wählen Sie **Zeilenfarbe**, um alle Zeilen mit demselben Wert einzufärben.

![Bestellungen mit einer Farbe für jeden Status und vier ausgewählte Zellen](table-colors)

Um Zahlen nach ihrer Größe einzufärben, klicken Sie auf das Augensymbol und wählen Sie **Zahlen nach Größe einfärben**.

## Summen

Wählen Sie mehrere Zellen aus, um Anzahl, Summe, Durchschnitt, Minimum und Maximum in der Symbolleiste zu sehen.

## Tabelle neu laden
key: reload

Um die Tabelle in Abständen neu zu laden, klicken Sie auf das Augensymbol und wählen Sie unter **Automatisch aktualisieren** ein Intervall aus. Solange die Tabelle Änderungen enthält, die Sie noch nicht übernommen haben, lädt ripgrip sie nicht neu.
