# Diagramme, Karten und Spaltenübersicht

## Diagramm
where: Balkensymbol unter einer Tabelle oder einem Ergebnis

Sie können eine Tabelle oder ein Abfrageergebnis als Diagramm darstellen. Wählen Sie dazu die Spalten für die X- und die Y-Achse aus.

- Zeilen mit demselben X-Wert können als Summe, Durchschnitt oder Anzahl zusammengefasst werden.
- Datumsangaben können nach Tag, Woche, Monat oder Jahr gruppiert werden.
- Wenn Sie unter **Aufteilen nach** eine Spalte auswählen, wird für jeden Wert der Spalte eine eigene Linie angezeigt.

![Bestellungen mit einer Linie für jeden Status](chart)

Als Darstellung stehen Balken, Linien und Punkte zur Auswahl. Für ein Histogramm wählen Sie für die X-Achse **Bereiche (Histogramm)** aus.

Über die Schaltfläche rechts können Sie das Diagramm als PNG- oder SVG-Datei speichern oder in die Zwischenablage kopieren.

: Diagramme enthalten nur die geladenen Zeilen. Es werden bis zu 8 Linien angezeigt, die übrigen Werte werden als „Andere“ zusammengefasst. Unter Linux können Diagramme nicht in die Zwischenablage kopiert werden.

## Karte
where: Kartensymbol unter einer Tabelle oder einem Ergebnis

Tabellen und Ergebnisse, die Ortsangaben enthalten, können auf einer Karte angezeigt werden. Das Kartensymbol ist nur bei den folgenden Arten von Ortsangaben verfügbar:

- Geometrien aus PostGIS und MySQL
- GeoJSON und WKT
- Spalten mit Breiten- und Längengrad

Klicken Sie auf einen Punkt auf der Karte, um die zugehörige Zeile auszuwählen.

![Neun Filialen auf der Karte](map)

Auf der Karte sind Küsten, Grenzen und Städte eingezeichnet, aber keine Straßen. Sie können die Karte ohne Internetverbindung verwenden.

## Spaltenübersicht
where: Rechtsklick auf einen Spaltennamen > Spaltenübersicht

In der Spaltenübersicht sehen Sie eine Zusammenfassung der Werte einer Spalte. Dazu gehören die Anzahl der leeren und der unterschiedlichen Werte, das Minimum, das Maximum und die Verteilung. Bei Textspalten werden zusätzlich die häufigsten Werte aufgelistet. Klicken Sie auf einen Wert, um nur die Zeilen mit diesem Wert anzuzeigen.

![Die Übersicht einer Spalte mit Zahlen](summary)

: Bei Tabellen werden bis zu 1.000.000 Zeilen gelesen. Um auch die übrigen Zeilen einzubeziehen, klicken Sie auf **Alle Zeilen lesen**.
