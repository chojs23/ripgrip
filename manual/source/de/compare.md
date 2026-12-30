# Vergleichen

## Struktur vergleichen
where: Rechtsklick auf ein Schema > Struktur vergleichen

Wählen Sie aus, welches Schema geändert werden soll. Das SQL darunter enthält die Änderungen für alle ausgewählten Unterschiede. Unterschiede, bei denen Daten gelöscht würden, sind standardmäßig nicht ausgewählt.

![Das Schema staging würde an shop angepasst](compare-structure)

Klicken Sie auf **Anwenden**, um das SQL auszuführen, oder auf **In Konsole öffnen**, um es vorher zu bearbeiten.

: Beide Schemas müssen denselben Datenbanktyp haben. Die Reihenfolge der Spalten wird nicht verglichen.

## Daten vergleichen
where: Rechtsklick auf eine Tabelle > Daten vergleichen

Die Zeilen werden anhand des Primärschlüssels zugeordnet. Neue Zeilen sind grün und gelöschte Zeilen grau markiert. Geänderte Zellen zeigen beide Werte. Das SQL können Sie wie [beim Bearbeiten von Daten](editing#submit) in der Vorschau prüfen und übernehmen.

![Die abweichenden Zeilen mit alten und neuen Werten](compare-data)

Um nur einen Teil der Zeilen zu vergleichen, geben Sie eine Bedingung ein. Es werden bis zu 10.000 Unterschiede angezeigt.

## Ergebnisse vergleichen
where: Rechtsklick auf den Tab eines Ergebnisses > Vergleichen mit

Der Befehl vergleicht die geladenen Zeilen von zwei Ergebnissen. Die Ergebnisse können aus verschiedenen Datenquellen stammen.

## Texte vergleichen
menu: Bearbeiten > Vergleichen mit

Sie können eine Konsole oder Datei mit einer anderen oder mit der Zwischenablage vergleichen. Klicken Sie auf einen Pfeil, um eine Zeile auf die andere Seite zu kopieren.

![Eine Konsole und die Zwischenablage](compare-texts)
