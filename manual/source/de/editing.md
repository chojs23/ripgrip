# Daten bearbeiten

Änderungen werden erst in der Datenbank gespeichert, wenn Sie sie übernehmen.

![Eine geänderte, eine gelöschte und eine neue Zeile](edit-pending)

Geänderte Zellen sind blau, gelöschte Zeilen grau und neue Zeilen grün markiert.

## Zellen bearbeiten

Doppelklicken Sie auf eine Zelle, oder wählen Sie sie aus und drücken Sie {=enter}. Mit {=tab} wechseln Sie zur nächsten Zelle. Wenn Sie mehrere Zellen auswählen und einen Wert eingeben, wird er in alle ausgewählten Zellen eingetragen.

| | |
| --- | --- |
| {data.null} | Auf NULL setzen |
| {data.default} | Auf den Standardwert der Spalte setzen |
| {data.choose} | Aus einer Liste auswählen, bei Fremdschlüsseln, Enums und booleschen Werten |
| {data.sql} | SQL-Ausdruck eingeben, zum Beispiel `now()` |
| {data.clone} | Zeile duplizieren |
| {data.delete} | Ausgewählte Zeilen löschen |
| {=secondary-z} | Letzte Änderung rückgängig machen |

Über das Kontextmenü können Sie eine UUID erzeugen, den Wert einer Zelle in einer Datei speichern oder ihn aus einer Datei laden.

## Aus einer Tabellenkalkulation einfügen

Kopieren Sie Zellen in Excel oder einem anderen Programm und drücken Sie {=secondary-v}. Die Werte werden ab der ausgewählten Zelle eingefügt. Wenn nicht genügend Zeilen vorhanden sind, werden neue hinzugefügt.

## Änderungen übernehmen
key: run

Klicken Sie auf **Vorschau offener Änderungen**, um das SQL zu prüfen. Um die Änderungen zu übernehmen, klicken Sie auf den grünen Pfeil oder drücken Sie {run}. Alle Änderungen werden in einer Transaktion übernommen.

![Die Anweisungen für die oben gezeigten Änderungen](edit-preview)

Wenn eine Zelle seit dem Laden auch von einer anderen Person geändert wurde, fragt ripgrip, welcher Wert gespeichert werden soll.

![Eine Zelle mit zwei neuen Werten](edit-newer)

**Änderungen zurücksetzen** verwirft alle Änderungen, die Sie noch nicht übernommen haben.

## Einschränkungen

Folgendes können Sie nicht bearbeiten:

- Views und Ergebnisse, die aus mehreren Tabellen lesen
- Ergebnisse ohne den Primärschlüssel der Tabelle
- berechnete Spalten

Eine Tabelle ohne Primärschlüssel können Sie bearbeiten, wenn ripgrip ihre Zeilen unterscheiden kann.
