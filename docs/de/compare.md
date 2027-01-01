# Vergleichen

## Struktur vergleichen
where: Rechtsklick auf ein Schema > Struktur vergleichen

Sie können sich die Unterschiede zwischen zwei Schemas anzeigen lassen und eines der beiden an das andere anpassen.

1. Wählen Sie das Schema aus, das geändert werden soll.
2. Wählen Sie die Unterschiede aus, die angewendet werden sollen. Unterschiede, bei denen Daten gelöscht würden, sind standardmäßig nicht ausgewählt.
3. Prüfen Sie das SQL unten und klicken Sie auf **Anwenden…**. Wenn Sie das SQL vor dem Ausführen bearbeiten möchten, klicken Sie auf **In Konsole öffnen**.

![Das Schema staging würde an shop angepasst](compare-structure)

Um zwei Tabellen, Views oder Routinen zu vergleichen, wählen Sie beide im Explorer aus, klicken Sie mit der rechten Maustaste darauf und wählen Sie **Struktur vergleichen…** aus.

Wenn das zu ändernde Schema aus [SQL-Dateien](data-sources#sql-files) besteht, klicken Sie auf **Dateien aktualisieren…**, um die Unterschiede in die Dateien zu schreiben.

: Beide Schemas müssen denselben Datenbanktyp haben. Die Reihenfolge der Spalten wird nicht verglichen.

## Daten vergleichen
where: Rechtsklick auf eine Tabelle > Daten vergleichen

Sie können die Zeilen zweier Tabellen miteinander vergleichen. Dabei werden jeweils die Zeilen mit demselben Primärschlüssel verglichen. Hinzugefügte Zeilen werden grün und gelöschte Zeilen grau dargestellt. In Zellen mit unterschiedlichen Werten werden beide Werte angezeigt.

![Die abweichenden Zeilen mit alten und neuen Werten](compare-data)

Um die Unterschiede auf eine Tabelle anzuwenden, prüfen Sie das SQL und übernehmen Sie die Änderungen wie beim [Bearbeiten von Daten](editing#submit). Wenn Sie nur einen Teil der Zeilen vergleichen möchten, geben Sie eine Bedingung ein. Es werden bis zu 10.000 Unterschiede angezeigt.

## Ergebnisse vergleichen
where: Rechtsklick auf den Tab eines Ergebnisses > Vergleichen mit

Sie können zwei Abfrageergebnisse miteinander vergleichen, auch wenn sie aus verschiedenen Datenquellen stammen. Es werden nur die geladenen Zeilen verglichen.

## Änderungen seit der letzten Ausführung
menu: Ausführen > Erneut ausführen und Änderungen anzeigen

Sie können eine Abfrage erneut ausführen und sehen, welche Zeilen sich seit der letzten Ausführung geändert haben. Klicken Sie unter dem Ergebnis auf **Erneut ausführen und Änderungen anzeigen**.

![Die Zeilen, die sich seit der letzten Ausführung geändert haben](query-changes)

Um zum Ergebnis zurückzukehren, klicken Sie auf **Zurück zu allen Zeilen**.

## Texte vergleichen
menu: Bearbeiten > Vergleichen mit

Sie können den Text einer Konsole oder Datei mit einer anderen Konsole, einer anderen Datei oder der Zwischenablage vergleichen. Klicken Sie auf einen Pfeil, um die Zeile auf die andere Seite zu kopieren.

![Eine Konsole und die Zwischenablage](compare-texts)
