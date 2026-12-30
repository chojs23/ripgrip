# SQL-Editor

## Vervollständigung
key: editor.complete

Während der Eingabe wird eine Liste mit Vorschlägen geöffnet. Wählen Sie einen Vorschlag mit den Pfeiltasten oder mit {=ctrl-n} und {=ctrl-p} aus und fügen Sie ihn mit {=enter} oder {=tab} ein.

![Vorgeschlagene Joins nach JOIN](completion)

Neben Namen und Schlüsselwörtern enthält die Liste folgende Vorschläge:

- vollständige Joins auf Grundlage der Fremdschlüssel
- alle Spalten nach einem Alias und einem Punkt
- eine vollständige Zeile nach `INSERT INTO customers`
- Datenbanknamen nach `USE`

## Vorlagen
menu: Code > SQL-Vorlagen

Mit einer Vorlage fügen Sie ein Stück SQL ein, indem Sie den Namen der Vorlage eingeben. Zum Beispiel fügt `sel` den Text `SELECT * FROM` ein. Mit {=tab} wechseln Sie zum nächsten Platzhalter.

![Die Liste der Vorlagen](templates)

Um eine Vorlage zu erstellen, wählen Sie das SQL aus und klicken Sie im Menü **Code** auf **Als Vorlage speichern**. Platzhalter schreiben Sie in der Form `${name}`. `${selected}` steht für den ausgewählten Text.

Einige Vorlagen werden hinter einem Namen eingegeben. Aus `orders.from` wird `SELECT * FROM orders`, und aus `total.between` wird eine Bedingung für `total`.

| Nach | Vorlagen |
| --- | --- |
| einer Tabelle | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| einer Spalte | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## Prüfungen und Korrekturen
key: editor.changes editor.next-problem

ripgrip unterstreicht Probleme wie unbekannte Namen, `= NULL` und `DELETE` ohne `WHERE`. Insgesamt sind 38 Prüfungen verfügbar. Drücken Sie {editor.changes}, um die möglichen Korrekturen anzuzeigen, oder {editor.next-problem}, um zum nächsten Problem zu springen.

![Ein falscher Name und der Vorschlag, ihn zu ändern](editor-fixes)

Mit {editor.changes} können Sie außerdem `*` durch alle Spalten ersetzen, eine Unterabfrage in ein `WITH` verschieben und mehrere `OR`-Bedingungen zu `IN` zusammenfassen.

Einzelne Prüfungen können Sie unter **Einstellungen** > **SQL-Prüfungen** ausschalten. Das Panel **Probleme** listet die Probleme des geöffneten Tabs auf.

## Informationen und Navigation
key: editor.describe editor.definition

Zeigen Sie mit der Maus auf einen Namen oder drücken Sie {editor.describe}, um die Spalten einer Tabelle, den Typ einer Spalte oder die Argumente einer Funktion anzuzeigen. {editor.definition} springt zur Definition, und {editor.data} öffnet die Daten der Tabelle.

{editor.next-usage} springt zur nächsten Verwendung des Namens. Mit {editor.rename} benennen Sie einen Alias, eine Spalte oder eine Tabelle in der Anweisung um. Die Datenbank wird dabei nicht geändert.

## SQL formatieren
menu: Code > SQL formatieren
key: editor.format

Der Befehl formatiert die ausgewählten Anweisungen. Wenn nichts ausgewählt ist, wird der ganze Text formatiert.

```sql
select id,total from orders where status='paid' and total>100
```

Ergebnis:

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![Die Seite „SQL-Format“ in den Einstellungen](settings-format)

Das Format können Sie unter **Einstellungen** > **SQL-Format** ändern. Die Seite enthält 19 Optionen und ein Beispiel, an dem Sie ihre Wirkung sehen.

## Tastenkürzel zum Bearbeiten

| | |
| --- | --- |
| {editor.duplicate} | Zeile oder Auswahl duplizieren |
| {editor.delete-line} | Zeile löschen |
| {editor.move-line-up} {editor.move-line-down} | Zeile nach oben oder unten verschieben |
| {editor.comment} | Zeilen auskommentieren oder Kommentarzeichen entfernen |
| {editor.next-occurrence} | Nächstes Vorkommen des Wortes zur Auswahl hinzufügen |
| {editor.columns} | Spaltenauswahl |
| {editor.extend} {editor.shrink} | Auswahl erweitern oder verkleinern |
| {editor.surround} | Auswahl umschließen, zum Beispiel mit `coalesce( )` oder `CASE` |
| {paste-earlier} | Aus dem Verlauf der Zwischenablage einfügen |

## Lange Skripte

{editor.statements} listet die Anweisungen des Skripts auf, und {editor.next-statement} springt zur nächsten Anweisung. Um eine Anweisung einzuklappen, klicken Sie auf den Pfeil neben der Zeile. Zeilen zwischen `-- region` und `-- endregion` können Sie gemeinsam einklappen.
