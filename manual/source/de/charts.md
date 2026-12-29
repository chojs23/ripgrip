# Diagramme, Karten und Übersichten
Drei Wege, ohne Abfrage zu sehen, was in einer Tabelle steckt.

## Diagramm
where: Knopf mit den Balken, über einer Tabelle oder einem Ergebnis

Wählen Sie die Spalten für X und Y. Zeilen mit demselben X werden als Summe, Durchschnitt oder Anzahl zusammengefasst, Datumswerte nach Tag, Woche, Monat oder Jahr. **Aufteilen nach** zeichnet für jeden Wert einer weiteren Spalte eine eigene Linie.

![Bestellungen als Linie je Status](chart)

Es gibt Balken, Linien und Punkte. Für ein Histogramm wählen Sie bei X **Bereiche (Histogramm)**.

Der Knopf rechts speichert das Diagramm als PNG oder SVG oder kopiert es für eine Mail oder ein Dokument.

: Das Diagramm zeigt die geladenen Zeilen, nicht die ganze Tabelle. Mehr als 8 Linien gibt es nicht, der Rest wird zu „Andere“. Kopieren geht unter Linux nicht.

## Karte
where: Knopf mit der Karte, über einer Tabelle oder einem Ergebnis

Der Knopf erscheint, wenn eine Tabelle Orte enthält: Geometrien aus PostGIS oder MySQL, GeoJSON, WKT oder zwei Spalten mit Breiten- und Längengrad. Ein Klick auf einen Punkt wählt seine Zeile aus.

![Neun Filialen auf der Karte](map)

Die Karte zeigt Küsten, Grenzen und Städte, aber keine Straßen. Sie ist Teil von ripgrip, aus dem Internet wird nichts geladen.

## Spaltenübersicht
where: Rechtsklick auf einen Spaltennamen > Spaltenübersicht

Wie viele Werte fehlen, wie viele verschieden sind, der kleinste, der größte und die Verteilung. Bei Texten stehen dort die häufigsten Werte. Ein Klick auf einen filtert danach.

![Die Übersicht einer Spalte mit Zahlen](summary)

: Bei einer Tabelle liest der Server bis zu 1.000.000 Zeilen. **Alle Zeilen lesen** liest auch den Rest.
