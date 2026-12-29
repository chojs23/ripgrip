# SQL-Editor
Vervollständigung, Prüfungen und Tastenkürzel für SQL. Der Editor kennt die Tabellen Ihrer Datenbank und den Dialekt des Servers.

## Vervollständigung
key: editor.complete

Vorschläge kommen beim Tippen. {=enter} oder {=tab} übernimmt einen. Mit den Pfeiltasten oder {=ctrl-n} und {=ctrl-p} bewegen Sie sich in der Liste.

![Vorgeschlagene Joins nach JOIN](completion)

Außer Namen und Schlüsselwörtern gibt es:

- ganze Joins, abgeleitet aus den Fremdschlüsseln
- alle Spalten nach einem Alias und einem Punkt
- eine komplette Zeile nach `INSERT INTO customers`
- Datenbanken nach `USE`

## Vorlagen
menu: Code > SQL-Vorlagen

Tippen Sie `sel` und übernehmen Sie den Vorschlag, dann steht dort `SELECT * FROM`. {=tab} springt zur nächsten Lücke.

![Die Liste der Vorlagen](templates)

Für eine eigene Vorlage wählen Sie SQL aus und dann im Menü **Code** den Punkt **Als Vorlage speichern…**. Lücken schreiben Sie als `${name}`, und bei `${selected}` landet der ausgewählte Text.

Manche Vorlagen stehen hinter einem Namen. Aus `orders.from` wird `SELECT * FROM orders`, aus `total.between` eine Bedingung.

| Hinter | Vorlagen |
| --- | --- |
| einer Tabelle | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| einer Spalte | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## Prüfungen und Korrekturen
key: editor.changes editor.next-problem

Eine Wellenlinie markiert ein Problem: einen Namen, den es nicht gibt, `= NULL`, ein `DELETE` ohne `WHERE` und 35 weitere. {editor.changes} zeigt, was sich dagegen tun lässt. {editor.next-problem} springt zum nächsten.

![Ein falscher Name und der Vorschlag, ihn zu ändern](editor-fixes)

{editor.changes} hilft auch dort, wo nichts falsch ist: Es ersetzt `*` durch alle Spalten, zieht eine Unterabfrage in ein `WITH` oder macht aus mehreren `OR` ein `IN`.

Einzelne Prüfungen schalten Sie unter **Einstellungen** > **SQL-Prüfungen** aus. Das Panel **Probleme** listet alle Funde im offenen Tab auf.

## Nachsehen und hinspringen
key: editor.describe editor.definition

Halten Sie den Mauszeiger auf einen Namen oder drücken Sie {editor.describe}, um zu sehen, was er bedeutet: die Spalten einer Tabelle, den Typ einer Spalte, die Argumente einer Funktion. {editor.definition} springt dorthin, wo er herkommt. {editor.data} öffnet die Daten der Tabelle.

{editor.next-usage} springt zur nächsten Stelle mit demselben Namen. {editor.rename} benennt einen Alias, eine Spalte oder eine Tabelle in der ganzen Anweisung um. Die Datenbank selbst bleibt, wie sie ist.

## Formatieren
menu: Code > SQL formatieren
key: editor.format

```sql
select id,total from orders where status='paid' and total>100
```

wird zu

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![Die Seite „SQL-Format“ in den Einstellungen](settings-format)

In den Einstellungen gibt es dafür 19 Optionen und ein Beispiel, das sich beim Ausprobieren mitändert.

## Schneller schreiben

| | |
| --- | --- |
| {editor.duplicate} | Zeile oder Auswahl verdoppeln |
| {editor.delete-line} | Zeile löschen |
| {editor.move-line-up} {editor.move-line-down} | Zeile verschieben |
| {editor.comment} | Zeilen auskommentieren oder wieder einkommentieren |
| {editor.next-occurrence} | Nächstes gleiches Wort dazunehmen, für mehrere Cursor auf einmal |
| {editor.columns} | Spaltenblock auswählen |
| {editor.extend} {editor.shrink} | Auswahl vergrößern oder verkleinern: Wort, Bedingung, Klausel, Anweisung |
| {editor.surround} | Auswahl umschließen, etwa mit `coalesce( )` oder `CASE` |
| {paste-earlier} | Früher Kopiertes einfügen |

## Lange Skripte

{editor.statements} listet alle Anweisungen des Skripts auf. {editor.next-statement} springt zur nächsten. Der Pfeil neben einer Zeile klappt sie ein. Zeilen zwischen `-- region` und `-- endregion` klappen gemeinsam ein.
