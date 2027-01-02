# SQL-Editor

## Vervollständigung
key: editor.complete

Während der Eingabe werden Vorschläge angezeigt. Wählen Sie einen Eintrag mit den Pfeiltasten oder mit {=ctrl-n} und {=ctrl-p} aus und drücken Sie {=enter} oder {=tab}, um ihn einzufügen.

![Vorgeschlagene Joins nach JOIN](completion)

Neben Tabellennamen, Spaltennamen und Schlüsselwörtern werden auch folgende Elemente vorgeschlagen:

- Vollständige Joins auf Grundlage der Fremdschlüssel
- Nach einem Alias und einem Punkt: alle Spalten
- Nach `INSERT INTO customers`: alle Werte einer Zeile
- Nach `SELECT` oder `GROUP BY`: alle Spalten auf einmal
- Nach `USE`: Datenbanknamen
- Nach `::` und bei neuen Spalten: Datentypen

Die Vervollständigung können Sie unter **Einstellungen** > **SQL-Editor** anpassen. Sie können zum Beispiel Tabellennamen einen Alias hinzufügen oder nur Namen aus dem aktuellen Schema vorschlagen lassen.

SQL in einer Zeichenfolge wird ebenfalls farbig dargestellt und vervollständigt, zum Beispiel nach `EXECUTE` oder `PREPARE … FROM`. Bei anderen Zeichenfolgen geben Sie davor `/* language=SQL */` ein.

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

Probleme in Ihrem SQL werden unterstrichen, zum Beispiel nicht vorhandene Namen, `= NULL` und `DELETE` ohne `WHERE`.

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
- {editor.arguments}: Argumente einer Funktion anzeigen
- {editor.definition}: Zur Definition wechseln
- {editor.data}: Daten der Tabelle öffnen
- {editor.next-usage}: Zur nächsten Verwendung des Namens wechseln
- {editor.usages}: Namen in allen Konsolen und Dateien suchen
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

Das Format können Sie unter **Einstellungen** > **SQL-Format** anpassen.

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

## Makros
menu: Bearbeiten > Makros

Sie können Tastatureingaben im Editor aufzeichnen und wiederholen.

1. Wählen Sie **Makros** > **Makroaufzeichnung starten oder beenden** aus.
2. Bearbeiten Sie den Text mit der Tastatur.
3. Klicken Sie in der Statusleiste auf **Makro wird aufgezeichnet** und geben Sie einen Namen ein, um das Makro zu speichern.

Um die letzte Aufzeichnung zu wiederholen, wählen Sie **Letztes Makro ausführen** aus. Gespeicherte Makros finden Sie unter **Makro ausführen…**.

## Vim-Modus

Um im Editor die Tasten von Vim zu verwenden, aktivieren Sie unter **Einstellungen** > **SQL-Editor** die Option **Vim-Modus**. Der aktuelle Modus wird in der Statusleiste angezeigt.

| | |
| --- | --- |
| `is` `as` | Die SQL-Anweisung an der Cursorposition, zum Beispiel `dis` oder `yas` |
| `gc` | Auskommentieren oder Auskommentierung aufheben, für eine Zeile `gcc` |
| `gd` | Zur Definition wechseln |
| `/` `?` | Vorwärts oder rückwärts suchen |
| `:s` `:%s` | In der Zeile oder im gesamten Text ersetzen |
| `:w` `:q` `:wq` | Tab speichern, schließen oder speichern und schließen |

Unter Windows und Linux sind `Ctrl+B`, `Ctrl+D`, `Ctrl+F`, `Ctrl+R`, `Ctrl+U` und `Ctrl+V` im normalen und im visuellen Modus Tasten von Vim.

## Lange Skripte

In einem Skript mit vielen Anweisungen können Sie mit {editor.statements} eine Liste der Anweisungen öffnen. Um zur nächsten Anweisung zu wechseln, drücken Sie {editor.next-statement}.

Um eine Anweisung einzuklappen, klicken Sie auf den Pfeil neben der Zeile. Zeilen zwischen `-- region` und `-- endregion` lassen sich gemeinsam einklappen.
