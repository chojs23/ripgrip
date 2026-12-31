# Tabellen

Doppelklicken Sie im Explorer auf eine Tabelle, um ihre Daten anzuzeigen. Standardmäßig werden 500 Zeilen pro Seite angezeigt.

## Zeilen filtern und sortieren

Wenn Sie nur bestimmte Zeilen anzeigen möchten, geben Sie im Feld `WHERE` eine SQL-Bedingung wie `status = 'paid'` ein. Während der Eingabe werden Spalten- und Funktionsnamen vorgeschlagen. Über das Uhrsymbol können Sie die letzten 20 Bedingungen aufrufen, die Sie für diese Tabelle verwendet haben.

![Das Feld „WHERE“ mit Vorschlägen](table-filter)

Klicken Sie auf einen Spaltennamen, um die Zeilen aufsteigend zu sortieren. Mit einem zweiten Klick sortieren Sie absteigend, mit einem dritten heben Sie die Sortierung auf. Um nach mehreren Spalten zu sortieren, halten Sie {=shift} gedrückt und klicken Sie auf die nächste Spalte.

Sie können auch filtern, ohne eine Bedingung einzugeben:

- Um nur die Zeilen mit demselben Wert anzuzeigen, klicken Sie mit der rechten Maustaste auf eine Zelle und wählen Sie **Filtern nach** aus.
- Um Werte aus einer Liste auszuwählen, klicken Sie mit der rechten Maustaste auf einen Spaltennamen und wählen Sie **Filtern…** aus.

![Die Werte einer Spalte mit der Anzahl der Zeilen](table-values)

Auch Abfrageergebnisse haben ein Filterfeld. Dieser Filter wird nur auf die bereits geladenen Zeilen angewendet.

## Seiten

Mit den Pfeilen unten links wechseln Sie zu einer anderen Seite. Klicken Sie auf die Anzahl der Zeilen, um alle Zeilen der Tabelle zu zählen, zur letzten Seite zu wechseln oder die Anzahl der Zeilen pro Seite zu ändern. Für alle Tabellen ändern Sie die Anzahl unter **Einstellungen** > **Daten**.

## Fremdschlüsseln folgen
key: data.follow data.peek

Sie können sich die Zeile anzeigen lassen, auf die ein Fremdschlüssel verweist.

- Drücken Sie {data.peek}, um die Zeile unter der Zelle anzuzeigen.
- Drücken Sie {data.follow}, um die Zeile in der Tabelle zu öffnen, zu der sie gehört.

Das funktioniert auch in umgekehrter Richtung. So können Sie zum Beispiel von der Zeile eines Kunden aus dessen Bestellungen anzeigen.

![Der Kunde einer Bestellung, unter der Zelle](table-peek)

Wenn die Datenbank keine Fremdschlüssel enthält, können Sie virtuelle Fremdschlüssel hinzufügen. Klicken Sie dazu im Explorer mit der rechten Maustaste auf die Tabelle und wählen Sie **Virtueller Fremdschlüssel…** aus. Virtuelle Fremdschlüssel werden nur in ripgrip gespeichert. Sie werden auch bei der Vervollständigung und in ER-Diagrammen berücksichtigt.

## Virtuelle Spalten und Views
where: Rechtsklick auf eine Tabelle > Virtuelle Spalte

Sie können eine Spalte hinzufügen, deren Werte mit einem SQL-Ausdruck berechnet werden, zum Beispiel `price * amount`.

Um eine Abfrage als View zu speichern, klicken Sie mit der rechten Maustaste auf ein Schema und wählen Sie **Virtuelle View…** aus. Virtuelle Spalten und Views werden nur in ripgrip gespeichert.

## Wert-Panel und Datensatz

Mit den Schaltflächen unten rechts öffnen Sie die folgenden Panels:

- **Wert-Panel anzeigen**: Hier sehen Sie den vollständigen Wert der ausgewählten Zelle. JSON wird formatiert, Bilder werden grafisch dargestellt.
- **Datensatz anzeigen**: Hier werden die Spalten der ausgewählten Zeile untereinander aufgelistet.

![Der Datensatz der zweiten Zeile](table-record)

Um die Zeilen und Spalten der ganzen Tabelle zu vertauschen, wählen Sie **Transponieren** aus.

## Spalten

Sie können die Anzeige der Spalten anpassen. Die Änderungen werden für jede Tabelle gespeichert.

- Um die Reihenfolge zu ändern, ziehen Sie einen Spaltennamen an die gewünschte Position.
- Um die Breite zu ändern, ziehen Sie am Rand der Spalte. Mit einem Doppelklick auf den Rand passen Sie die Breite an den Inhalt an.
- Um eine Spalte anzuheften oder auszublenden, klicken Sie mit der rechten Maustaste auf ihren Namen.
- Um in einer breiten Tabelle nach Spalten zu suchen oder mehrere Spalten ein- und auszublenden und zu verschieben, drücken Sie {data.columns}. Dort können Sie auch die Namen und Typen der Spalten kopieren.

## Zeilenfarben

Zeilen, die einen bestimmten Wert enthalten, können Sie farbig hervorheben. Klicken Sie mit der rechten Maustaste auf eine Zelle und wählen Sie **Zeilenfarbe** aus, um allen Zeilen mit demselben Wert eine Farbe zuzuweisen.

![Bestellungen mit einer Farbe für jeden Status und vier ausgewählte Zellen](table-colors)

Um Zahlen nach ihrer Größe einzufärben, klicken Sie auf das Augensymbol und wählen Sie **Zahlen nach Größe einfärben** aus.

## Summen

Wenn Sie mehrere Zellen auswählen, werden in der Symbolleiste Anzahl, Summe, Durchschnitt, Minimum und Maximum angezeigt.

## Tabelle neu laden
key: reload

Eine Tabelle kann in regelmäßigen Abständen neu geladen werden. Klicken Sie dazu auf das Augensymbol und wählen Sie unter **Automatisch aktualisieren** ein Intervall aus. Solange die Tabelle Änderungen enthält, die Sie noch nicht übernommen haben, wird sie nicht neu geladen.
