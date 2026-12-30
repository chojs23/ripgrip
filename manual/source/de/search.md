# Suche

## Tabellen, Konsolen und Dateien suchen
menu: Navigation > Gehe zu
key: go-to

Sie können Tabellen, Spalten, Konsolen, zuletzt verwendete Dateien, Befehle und Einstellungen nach Namen suchen. Drücken Sie {go-to}, geben Sie einen Teil des Namens ein und wählen Sie einen Eintrag aus der Liste aus.

![Tabellen und Spalten mit „cust“ im Namen](go-to)

## Befehle suchen
menu: Hilfe > Befehl suchen
key: commands

Sie können jeden Befehl von ripgrip nach Namen suchen und ausführen.

## Text in Dateien suchen
menu: Bearbeiten > In Dateien suchen
key: find-in-files

Sie können Text in allen Konsolen und in den Ordnern des Panels **Dateien** suchen. Reguläre Ausdrücke werden unterstützt.

Um Text zu ersetzen, drücken Sie {replace-in-files}. Vor dem Ersetzen werden alle Treffer angezeigt. Einzelne Treffer können Sie ausschließen.

Mit **SQL-Muster** können Sie SQL anhand der Struktur suchen. Namen zwischen `$`-Zeichen stehen für beliebiges SQL, Zeilenumbrüche und Kommentare werden ignoriert. Mit `nvl($a$, $b$)` finden Sie zum Beispiel alle Aufrufe von `nvl` mit zwei Argumenten und können sie durch `coalesce($a$, $b$)` ersetzen.

## Werte in Tabellen suchen
menu: Bearbeiten > In Daten suchen
key: find-in-data

Wenn Sie nicht wissen, in welcher Tabelle ein Wert enthalten ist, können Sie die Daten aller Tabellen danach durchsuchen.

![Drei Produkte mit dem Wort „lamp“](find-in-data)

Bei der Suche wird für jede Tabelle eine Abfrage ausgeführt. Da die Zeit und die Anzahl der Zeilen pro Tabelle begrenzt sind, werden in großen Tabellen möglicherweise nicht alle Treffer angezeigt.

: Diese Funktion ist nur für SQL-Datenbanken verfügbar. Binärspalten werden nicht durchsucht.

## Zurück und vorwärts navigieren
key: back forward

Um zur vorherigen Position zurückzukehren, drücken Sie {back}. Mit {forward} gelangen Sie wieder nach vorn. Um zur Position Ihrer letzten Änderung zu wechseln, drücken Sie {last-edit}.

## Lesezeichen
menu: Navigation > Lesezeichen umschalten
key: bookmark

Sie können Lesezeichen für Zeilen und Tabs setzen. Alle Lesezeichen werden im Panel **Lesezeichen** aufgelistet. Dort können Sie zu jedem Lesezeichen auch eine Notiz hinzufügen.
