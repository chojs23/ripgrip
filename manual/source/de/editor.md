# SQL-Editor

## Vervollständigung
key: editor.complete

Während der Eingabe werden Vorschläge angezeigt. Wählen Sie einen Eintrag mit den Pfeiltasten oder mit {=ctrl-n} und {=ctrl-p} aus und drücken Sie {=enter} oder {=tab}, um ihn einzufügen.

![Vorgeschlagene Joins nach JOIN](completion)

Neben Tabellennamen, Spaltennamen und Schlüsselwörtern werden auch folgende Elemente vorgeschlagen:

- Vollständige Joins auf Grundlage der Fremdschlüssel
- Nach einem Alias und einem Punkt: alle Spalten
- Nach `INSERT INTO customers`: alle Werte einer Zeile
- Nach `USE`: Datenbanknamen

## Vorlagen
menu: Code > SQL-Vorlagen

Mit Vorlagen fügen Sie häufig verwendetes SQL über einen kurzen Namen ein. Geben Sie zum Beispiel `sel` ein und wählen Sie den Eintrag in der Liste aus, um `SELECT * FROM` einzufügen. Enthält die Vorlage Platzhalter, wechseln Sie mit {=tab} zum nächsten.

![Die Liste der Vorlagen](templates)

Sie können auch eigene Vorlagen erstellen.

1. Wählen Sie das SQL aus, das Sie als Vorlage verwenden möchten.
2. Wählen Sie im Menü **Code** den Befehl **Als Vorlage speichern…** aus.
3. Geben Sie Platzhalter im Format `${name}` ein. `${selected}` wird durch den Text ersetzt, der beim Verwenden der Vorlage ausgewählt ist.

Einige Vorlagen werden durch einen Punkt getrennt hinter dem Namen einer Tabelle oder Spalte eingegeben. So wird `orders.from` durch `SELECT * FROM orders` ersetzt und `total.between` durch eine Bedingung für die Spalte `total`.

| Nach | Vorlagen |
| --- | --- |
| einer Tabelle | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| einer Spalte | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## Prüfungen und Korrekturen
key: editor.changes editor.next-problem

Probleme in Ihrem SQL werden unterstrichen. Es gibt 38 Prüfungen, zum Beispiel auf nicht vorhandene Namen, auf `= NULL` und auf `DELETE` ohne `WHERE`.

- Um die verfügbaren Korrekturen anzuzeigen, drücken Sie {editor.changes}.
- Um zum nächsten Problem zu wechseln, drücken Sie {editor.next-problem}.

![Ein falscher Name und der Vorschlag, ihn zu ändern](editor-fixes)

Mit {editor.changes} können Sie auch SQL umformen, das keine Probleme enthält, zum Beispiel:

- `*` durch die Namen aller Spalten ersetzen
- Eine Unterabfrage in `WITH` verschieben
- Mehrere `OR`-Bedingungen zu `IN` zusammenfassen

Einzelne Prüfungen können Sie unter **Einstellungen** > **SQL-Prüfungen** deaktivieren. Alle Probleme des geöffneten Tabs werden im Panel **Probleme** aufgelistet.

## Informationen und Navigation
key: editor.describe editor.definition

Bewegen Sie den Mauszeiger auf einen Namen, um die Spalten einer Tabelle, den Typ einer Spalte oder die Argumente einer Funktion anzuzeigen. Für den Namen am Cursor können Sie außerdem die folgenden Tastenkürzel verwenden:

- {editor.describe}: Informationen anzeigen
- {editor.definition}: Zur Definition wechseln
- {editor.data}: Daten der Tabelle öffnen
- {editor.next-usage}: Zur nächsten Verwendung des Namens wechseln
- {editor.rename}: Umbenennen

Beim Umbenennen werden alle Vorkommen eines Alias, einer Spalte oder einer Tabelle in der Anweisung geändert. Die Namen in der Datenbank bleiben unverändert.

## SQL formatieren
menu: Code > SQL formatieren
key: editor.format

Sie können Ihr SQL mit einheitlichen Zeilenumbrüchen und Einzügen formatieren. Wenn Sie Anweisungen ausgewählt haben, wird nur die Auswahl formatiert, andernfalls der ganze Text.

```sql
select id,total from orders where status='paid' and total>100
```

Das SQL oben wird wie folgt geändert:

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![Die Seite „SQL-Format“ in den Einstellungen](settings-format)

Das Format können Sie unter **Einstellungen** > **SQL-Format** anpassen. Dort stehen 19 Optionen zur Verfügung. Ein Beispiel zeigt, wie sich Ihre Einstellungen auswirken.

## Tastenkürzel zum Bearbeiten

| | |
| --- | --- |
| {editor.duplicate} | Zeile oder Auswahl duplizieren |
| {editor.delete-line} | Zeile löschen |
| {editor.move-line-up} {editor.move-line-down} | Zeile nach oben oder unten verschieben |
| {editor.comment} | Zeilen auskommentieren oder Auskommentierung aufheben |
| {editor.next-occurrence} | Nächstes Vorkommen des Wortes zur Auswahl hinzufügen |
| {editor.columns} | Spaltenauswahl |
| {editor.extend} {editor.shrink} | Auswahl erweitern oder verkleinern |
| {editor.surround} | Auswahl umschließen, zum Beispiel mit `coalesce( )` oder `CASE` |
| {paste-earlier} | Früher kopierten Text einfügen |

## Lange Skripte

In einem Skript mit vielen Anweisungen können Sie mit {editor.statements} eine Liste der Anweisungen öffnen. Um zur nächsten Anweisung zu wechseln, drücken Sie {editor.next-statement}.

Um eine Anweisung einzuklappen, klicken Sie auf den Pfeil neben der Zeile. Zeilen zwischen `-- region` und `-- endregion` lassen sich gemeinsam einklappen.
