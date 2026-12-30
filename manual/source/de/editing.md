# Daten bearbeiten

Daten können Sie direkt in Tabellen und Abfrageergebnissen bearbeiten. Ihre Änderungen werden erst in der Datenbank gespeichert, wenn Sie sie übernehmen.

![Eine geänderte, eine gelöschte und eine neue Zeile](edit-pending)

Geänderte Zellen werden blau, gelöschte Zeilen grau und neue Zeilen grün dargestellt.

## Zellen bearbeiten

Doppelklicken Sie auf eine Zelle oder wählen Sie die Zelle aus und drücken Sie {=enter}. Geben Sie einen Wert ein und drücken Sie {=tab}, um zur nächsten Zelle zu wechseln. Wenn Sie mehrere Zellen auswählen und einen Wert eingeben, wird er in alle ausgewählten Zellen eingetragen.

Außerdem können Sie Zellen oder Zeilen auswählen und die folgenden Tastenkürzel verwenden:

| | |
| --- | --- |
| {data.null} | Auf NULL setzen |
| {data.default} | Auf den Standardwert der Spalte setzen |
| {data.choose} | Aus einer Liste auswählen (Fremdschlüssel, Enums, boolesche Werte) |
| {data.sql} | SQL-Ausdruck eingeben, zum Beispiel `now()` |
| {data.clone} | Zeile duplizieren |
| {data.delete} | Ausgewählte Zeilen löschen |
| {=secondary-z} | Letzte Änderung rückgängig machen |

Klicken Sie mit der rechten Maustaste auf eine Zelle, um eine UUID zu erzeugen, den Wert in einer Datei zu speichern oder einen Wert aus einer Datei zu laden.

## Aus einer Tabellenkalkulation einfügen

Zellen, die Sie in Excel oder einem ähnlichen Programm kopiert haben, können Sie in eine Tabelle einfügen. Wählen Sie die erste Zelle des Zielbereichs aus und drücken Sie {=secondary-v}. Wenn nicht genügend Zeilen vorhanden sind, werden neue Zeilen hinzugefügt.

## Änderungen übernehmen
key: run

1. Klicken Sie auf **Vorschau offener Änderungen** und prüfen Sie das SQL.
2. Klicken Sie auf den grünen Pfeil oder drücken Sie {run}.

Alle Änderungen werden in einer einzigen Transaktion gespeichert.

![Die Anweisungen für die oben gezeigten Änderungen](edit-preview)

Hat ein anderer Benutzer dieselbe Zelle geändert, nachdem Sie die Daten geladen haben, werden Sie gefragt, welcher Wert gespeichert werden soll.

![Eine Zelle mit zwei neuen Werten](edit-newer)

Um alle Änderungen zu verwerfen, die Sie noch nicht übernommen haben, klicken Sie auf **Änderungen zurücksetzen**.

## Einschränkungen

Die folgenden Daten können nicht bearbeitet werden:

- Views
- Ergebnisse, die aus mehreren Tabellen stammen
- Ergebnisse, die den Primärschlüssel der Tabelle nicht enthalten
- Berechnete Spalten

In einer Tabelle ohne Primärschlüssel können Sie Zeilen nicht bearbeiten, die in allen Spalten mit einer anderen Zeile übereinstimmen.
