# Daten bearbeiten
Änderungen bleiben im Fenster, bis Sie sie übernehmen. Dann werden alle geschrieben oder keine.

![Eine geänderte, eine gelöschte und eine neue Zeile](edit-pending)

Blaue Zellen sind geändert, graue Zeilen werden gelöscht, grüne sind neu.

## Zellen ändern

Doppelklicken Sie auf eine Zelle, oder drücken Sie {=enter} und tippen Sie. {=tab} geht zur nächsten Zelle. Soll ein Wert in viele Zellen, wählen Sie diese vorher aus.

| | |
| --- | --- |
| {data.null} | Auf NULL setzen |
| {data.default} | Auf den Standardwert der Spalte setzen |
| {data.choose} | Aus einer Liste wählen, bei Fremdschlüsseln, Enums und Wahrheitswerten |
| {data.sql} | SQL statt eines Werts eingeben, zum Beispiel `now()` |
| {data.clone} | Kopie der Zeile anfügen |
| {data.delete} | Ausgewählte Zeilen löschen |
| {=secondary-z} | Letzte Änderung rückgängig machen |

Das Kontextmenü kann außerdem eine UUID erzeugen und eine Zelle aus einer Datei laden oder in eine Datei speichern.

## Aus einer Tabellenkalkulation einfügen

Kopieren Sie Zellen in Excel oder einer anderen Tabelle und drücken Sie {=secondary-v}. Sie füllen die Tabelle ab der ausgewählten Zelle, fehlende Zeilen kommen dazu.

## Übernehmen
key: run

**Vorschau offener Änderungen** zeigt das SQL. Der grüne Pfeil oder {run} übernimmt alles in einer Transaktion.

![Die Anweisungen zu den Änderungen oben](edit-preview)

Hat inzwischen jemand anderes eine Ihrer Zellen geändert, fragt ripgrip, welcher Wert gelten soll:

![Eine Zelle mit zwei neuen Werten](edit-newer)

**Änderungen zurücksetzen** verwirft, was noch nicht übernommen ist.

## Was sich nicht bearbeiten lässt

- Views und Ergebnisse, die aus mehreren Tabellen lesen
- Ergebnisse ohne den Primärschlüssel ihrer Tabelle
- Berechnete Spalten

Tabellen ohne Primärschlüssel funktionieren, solange ripgrip ihre Zeilen unterscheiden kann.
