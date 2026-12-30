# Tabellen

Um eine Tabelle zu öffnen, doppelklicken Sie im Explorer darauf. Auf jeder Seite werden 500 Zeilen angezeigt.

## Zeilen filtern und sortieren

Geben Sie im Feld `WHERE` eine SQL-Bedingung ein. Die Namen von Spalten und Funktionen werden dabei vervollständigt. Über das Uhrsymbol öffnen Sie die letzten 20 Bedingungen für diese Tabelle.

![Das Feld „WHERE“ mit Vorschlägen](table-filter)

Um nach einer Spalte zu sortieren, klicken Sie auf ihren Namen. Ein erneuter Klick kehrt die Reihenfolge um. Um nach mehreren Spalten zu sortieren, halten Sie {=shift} gedrückt und klicken Sie auf die nächste Spalte.

Sie können auch über das Kontextmenü filtern:

- Um nur Zeilen mit demselben Wert anzuzeigen, klicken Sie mit der rechten Maustaste auf eine Zelle und wählen Sie **Filtern nach**.
- Um aus einer Liste von Werten auszuwählen, klicken Sie mit der rechten Maustaste auf einen Spaltennamen und wählen Sie **Filtern**.

![Die Werte einer Spalte mit der Anzahl der Zeilen](table-values)

Abfrageergebnisse haben ebenfalls ein Filterfeld, das jedoch nur die geladenen Zeilen durchsucht.

## Seiten

Mit den Pfeilen oben links wechseln Sie zwischen den Seiten. Klicken Sie auf die Anzahl der Zeilen, um alle Zeilen zu zählen. Wie viele Zeilen eine Seite enthält, können Sie unter **Einstellungen** > **Daten** ändern.

## Fremdschlüsseln folgen
key: data.follow data.peek

{data.peek} zeigt unter der Zelle die Zeile an, auf die ein Fremdschlüssel verweist. {data.follow} öffnet diese Zeile in ihrer Tabelle. Das funktioniert auch in der Gegenrichtung, zum Beispiel von einem Kunden zu seinen Bestellungen.

![Der Kunde einer Bestellung, unter der Zelle](table-peek)

Wenn die Datenbank keine Fremdschlüssel enthält, klicken Sie im Explorer mit der rechten Maustaste auf die Tabelle und wählen Sie **Virtueller Fremdschlüssel**. Virtuelle Fremdschlüssel werden nur in ripgrip gespeichert. Auch die Vervollständigung und die ER-Diagramme verwenden sie.

## Wert-Panel und Datensatz

Mit den Schaltflächen oben rechts können Sie zwei Panels öffnen. **Wert-Panel anzeigen** zeigt den vollständigen Wert der ausgewählten Zelle an. JSON wird dabei formatiert, und Bilder werden dargestellt. **Datensatz anzeigen** zeigt die Werte der ausgewählten Zeile untereinander an.

![Der Datensatz der zweiten Zeile](table-record)

**Transponieren** vertauscht die Zeilen und Spalten der Tabelle.

## Spalten

Um eine Spalte zu verschieben, ziehen Sie ihren Namen. Um die Breite zu ändern, ziehen Sie den Rand der Spalte. Ein Doppelklick auf den Rand passt die Breite an den Inhalt an. Zum Anheften oder Ausblenden einer Spalte klicken Sie mit der rechten Maustaste auf ihren Namen. Diese Einstellungen werden für jede Tabelle gespeichert.

## Zeilenfarben

Um alle Zeilen mit demselben Wert einzufärben, klicken Sie mit der rechten Maustaste auf eine Zelle und wählen Sie **Zeilenfarbe**.

![Bestellungen mit einer Farbe für jeden Status und vier ausgewählte Zellen](table-colors)

Um Zahlen nach ihrer Größe einzufärben, klicken Sie auf das Augensymbol und wählen Sie **Zahlen nach Größe einfärben**.

## Summen

Wenn Sie mehrere Zellen auswählen, werden in der Symbolleiste Anzahl, Summe, Durchschnitt, Minimum und Maximum angezeigt.

## Tabelle neu laden
key: reload

Um die Tabelle regelmäßig neu zu laden, klicken Sie auf das Augensymbol und wählen Sie unter **Automatisch aktualisieren** ein Intervall aus. Solange die Tabelle Änderungen enthält, die Sie noch nicht übernommen haben, wird sie nicht neu geladen.
