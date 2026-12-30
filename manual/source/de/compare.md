# Vergleichen

## Struktur vergleichen
where: Rechtsklick auf ein Schema > Struktur vergleichen

Wählen Sie das Schema aus, das Sie ändern möchten. Das SQL darunter enthält die Änderungen für alle ausgewählten Unterschiede. Unterschiede, die Daten löschen würden, wählt ripgrip anfangs nicht aus.

![Das Schema staging würde an shop angepasst](compare-structure)

Klicken Sie auf **Anwenden**, um das SQL auszuführen, oder auf **In Konsole öffnen**, um es vorher zu bearbeiten.

: Beide Schemas müssen denselben Datenbanktyp haben. Die Reihenfolge der Spalten vergleicht ripgrip nicht.

## Daten vergleichen
where: Rechtsklick auf eine Tabelle > Daten vergleichen

ripgrip ordnet die Zeilen über den Primärschlüssel einander zu. Neue Zeilen sind grün und gelöschte Zeilen grau markiert. Geänderte Zellen zeigen beide Werte. Das SQL können Sie wie [beim Bearbeiten von Daten](editing#submit) in der Vorschau prüfen und übernehmen.

![Die abweichenden Zeilen mit alten und neuen Werten](compare-data)

Um nur einen Teil der Zeilen zu vergleichen, geben Sie eine Bedingung ein. Die Liste zeigt bis zu 10.000 Unterschiede.

## Ergebnisse vergleichen
where: Rechtsklick auf den Tab eines Ergebnisses > Vergleichen mit

Der Befehl vergleicht die geladenen Zeilen von zwei Ergebnissen. Die Ergebnisse können aus verschiedenen Datenquellen stammen.

## Texte vergleichen
menu: Bearbeiten > Vergleichen mit

Sie können eine Konsole oder Datei mit einer anderen oder mit der Zwischenablage vergleichen. Klicken Sie auf einen Pfeil, um eine Zeile auf die andere Seite zu kopieren.

![Eine Konsole und die Zwischenablage](compare-texts)
