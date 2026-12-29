# Tabellen
Ein Doppelklick auf eine Tabelle im Explorer zeigt ihre Zeilen, jeweils 500.

## Filtern und sortieren

Schreiben Sie hinter `WHERE` eine Bedingung wie in SQL. Das Feld schlägt Spalten und Funktionen vor, und hinter der Uhr stehen die letzten 20 Bedingungen dieser Tabelle.

![Das WHERE-Feld mit Vorschlägen](table-filter)

Ein Klick auf einen Spaltennamen sortiert danach, ein zweiter kehrt die Richtung um. Halten Sie {=shift} gedrückt, kommt eine zweite Spalte dazu.

Zwei andere Wege sind oft schneller:

- **Filtern nach** im Kontextmenü einer Zelle zeigt alle Zeilen mit demselben Wert.
- **Filtern…** im Kontextmenü eines Spaltennamens öffnet eine Liste der Werte.

![Die Werte einer Spalte mit der Zahl der Zeilen](table-values)

Auch Abfrageergebnisse haben ein Filterfeld. Es durchsucht nur die geladenen Zeilen.

## Seiten

Mit den Pfeilen oben links blättern Sie. Ein Klick auf die Zeilenzahl zählt alle Zeilen. Wie viele auf eine Seite passen, steht unter **Einstellungen** > **Daten**.

## Fremdschlüsseln folgen
key: data.follow data.peek

{data.peek} zeigt die Zeile hinter einem Fremdschlüssel, ohne dass Sie die Tabelle verlassen. {data.follow} springt hin. Beides geht auch andersherum, vom Kunden zu den Bestellungen.

![Der Kunde einer Bestellung, unter der Zelle](table-peek)

Hat die Datenbank keine Fremdschlüssel, legen Sie eigene an: Rechtsklick auf die Tabelle im Explorer, dann **Virtueller Fremdschlüssel…**. Den kennt nur ripgrip, aber auch die Vervollständigung und die ER-Diagramme benutzen ihn.

## Lange Werte und breite Zeilen

Die beiden Knöpfe oben rechts öffnen ein Panel neben der Tabelle. **Wert-Panel anzeigen** zeigt den ganzen Text einer Zelle, JSON auf mehrere Zeilen verteilt und Bilder als Bilder. **Datensatz anzeigen** zeigt die Zeile von oben nach unten.

![Der Datensatz der zweiten Zeile](table-record)

**Transponieren** vertauscht Zeilen und Spalten der ganzen Tabelle.

## Spalten

Ziehen Sie am Spaltennamen, um die Spalte zu verschieben, und an ihrem Rand, um die Breite zu ändern. Ein Doppelklick auf den Rand passt sie dem Inhalt an. Im Kontextmenü des Namens lässt sich eine Spalte links anheften oder ausblenden. ripgrip merkt sich das für jede Tabelle.

## Farben

**Zeilenfarbe** im Kontextmenü einer Zelle färbt alle Zeilen mit diesem Wert ein, zum Beispiel jeden Status anders.

![Bestellungen mit einer Farbe je Status und vier ausgewählte Zellen](table-colors)

**Zahlen nach Größe einfärben** im Menü des Auges macht aus den Zahlen eine Heatmap.

## Summen

Sind mehrere Zellen ausgewählt, zeigt die Symbolleiste ihre Anzahl, die Summe, den Durchschnitt sowie den kleinsten und größten Wert.

## Neu laden
key: reload

**Automatisch aktualisieren** im Menü des Auges lädt alle paar Sekunden neu. Solange es offene Änderungen gibt, wartet es.
