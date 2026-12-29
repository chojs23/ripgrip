# Vergleichen
Findet die Unterschiede zwischen zwei Schemas, Tabellen, Ergebnissen oder Texten und schreibt das SQL, das sie beseitigt.

## Struktur
where: Rechtsklick auf ein Schema > Struktur vergleichen

Wählen Sie, welche Seite geändert wird. Jeder Unterschied hat ein Häkchen, und das SQL darunter enthält, was angekreuzt ist. Unterschiede, bei denen Daten gelöscht würden, sind anfangs nicht angekreuzt.

![staging würde an shop angeglichen](compare-structure)

**Anwenden…** führt es aus, mit **In Konsole öffnen** können Sie es vorher noch ändern.

: Beide Schemas müssen vom gleichen Datenbanktyp sein. Die Reihenfolge der Spalten zählt nicht.

## Daten
where: Rechtsklick auf eine Tabelle > Daten vergleichen

Zeilen werden über den Primärschlüssel zugeordnet. Neue sind grün, gelöschte grau, und geänderte Zellen zeigen beide Werte. Wie beim [Bearbeiten](editing#submit) können Sie das SQL ansehen, bevor Sie es übernehmen.

![Die abweichenden Zeilen mit alten und neuen Werten](compare-data)

Eine Bedingung beschränkt den Vergleich auf die Zeilen, um die es geht. Angezeigt werden bis zu 10.000 Unterschiede.

## Ergebnisse
where: Rechtsklick auf den Tab eines Ergebnisses > Vergleichen mit

Vergleicht die geladenen Zeilen zweier Abfragen, auch aus verschiedenen Datenquellen.

## Texte
menu: Bearbeiten > Vergleichen mit

Vergleicht eine Konsole oder Datei mit einer anderen oder mit der Zwischenablage. Die Pfeile übernehmen einzelne Zeilen.

![Eine Konsole und die Zwischenablage](compare-texts)
