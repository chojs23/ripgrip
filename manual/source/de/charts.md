# Diagramme, Karten und Spaltenübersicht

## Diagramm
where: Balkensymbol über einer Tabelle oder einem Ergebnis

Wählen Sie die Spalten für X und Y aus. ripgrip fasst Zeilen mit demselben X-Wert als Summe, Durchschnitt oder Anzahl zusammen. Datumsangaben können Sie nach Tag, Woche, Monat oder Jahr gruppieren. Wenn Sie unter **Aufteilen nach** eine Spalte auswählen, enthält das Diagramm für jeden Wert dieser Spalte eine eigene Linie.

![Bestellungen mit einer Linie für jeden Status](chart)

Zur Auswahl stehen Balken, Linien und Punkte. Für ein Histogramm wählen Sie bei X **Bereiche (Histogramm)** aus.

Über die Schaltfläche rechts können Sie das Diagramm als PNG oder SVG speichern oder in die Zwischenablage kopieren.

: Das Diagramm zeigt nur die geladenen Zeilen. Es enthält höchstens 8 Linien und fasst die übrigen Werte als „Andere“ zusammen. Unter Linux können Sie Diagramme nicht kopieren.

## Karte
where: Kartensymbol über einer Tabelle oder einem Ergebnis

Das Symbol erscheint, wenn die Tabelle eine Spalte mit Ortsangaben enthält. ripgrip unterstützt Geometrien aus PostGIS und MySQL, GeoJSON, WKT sowie Breiten- und Längengrad in zwei Spalten. Klicken Sie auf einen Punkt, um seine Zeile auszuwählen.

![Neun Filialen auf der Karte](map)

Die Karte zeigt Küsten, Grenzen und Städte, aber keine Straßen. Sie funktioniert ohne Internetverbindung.

## Spaltenübersicht
where: Rechtsklick auf einen Spaltennamen > Spaltenübersicht

Die Übersicht zeigt die Anzahl der leeren und der verschiedenen Werte, das Minimum und Maximum sowie die Verteilung. Bei Textspalten zeigt sie die häufigsten Werte. Klicken Sie auf einen Wert, um danach zu filtern.

![Die Übersicht einer Spalte mit Zahlen](summary)

: Bei einer Tabelle liest ripgrip bis zu 1.000.000 Zeilen. Mit **Alle Zeilen lesen** liest es auch die übrigen.
