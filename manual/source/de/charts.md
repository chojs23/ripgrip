# Diagramme, Karten und Spaltenübersicht

## Diagramm
where: Balkensymbol über einer Tabelle oder einem Ergebnis

Wählen Sie die Spalten für X und Y aus. Zeilen mit demselben X-Wert werden als Summe, Durchschnitt oder Anzahl zusammengefasst. Datumsangaben können Sie nach Tag, Woche, Monat oder Jahr gruppieren. Wenn Sie unter **Aufteilen nach** eine Spalte auswählen, enthält das Diagramm für jeden Wert dieser Spalte eine eigene Linie.

![Bestellungen mit einer Linie für jeden Status](chart)

Die Daten können als Balken, Linien oder Punkte dargestellt werden. Für ein Histogramm wählen Sie bei X **Bereiche (Histogramm)** aus.

Über die Schaltfläche rechts können Sie das Diagramm als PNG oder SVG speichern oder in die Zwischenablage kopieren.

: Das Diagramm zeigt nur die geladenen Zeilen. Es enthält höchstens 8 Linien, und die übrigen Werte werden als „Andere“ zusammengefasst. Unter Linux wird das Kopieren nicht unterstützt.

## Karte
where: Kartensymbol über einer Tabelle oder einem Ergebnis

Das Symbol wird angezeigt, wenn die Tabelle eine Spalte mit Ortsangaben enthält. Unterstützt werden Geometrien aus PostGIS und MySQL, GeoJSON, WKT sowie Breiten- und Längengrad in zwei Spalten. Klicken Sie auf einen Punkt, um seine Zeile auszuwählen.

![Neun Filialen auf der Karte](map)

Die Karte zeigt Küsten, Grenzen und Städte, aber keine Straßen. Eine Internetverbindung ist nicht erforderlich.

## Spaltenübersicht
where: Rechtsklick auf einen Spaltennamen > Spaltenübersicht

Die Übersicht zeigt die Anzahl der leeren und der verschiedenen Werte, das Minimum und Maximum sowie die Verteilung. Bei Textspalten werden die häufigsten Werte angezeigt. Klicken Sie auf einen Wert, um danach zu filtern.

![Die Übersicht einer Spalte mit Zahlen](summary)

: Bei einer Tabelle werden bis zu 1.000.000 Zeilen gelesen. Um auch die übrigen Zeilen zu lesen, klicken Sie auf **Alle Zeilen lesen**.
