# Abfragekonsole

In einer Konsole schreiben Sie SQL und führen es aus. Jede Konsole gehört zu einer Datenquelle. ripgrip speichert den Text automatisch.

![Eine Konsole nach drei Anweisungen, eine davon mit Fehler](console-ran)

## Anweisungen ausführen
menu: Ausführen > Ausführen oder übernehmen
key: run

{run} führt die Anweisung am Cursor oder den ausgewählten Text aus. Ein grüner Rahmen zeigt vorher, welche Anweisung das ist.

Nach der Ausführung steht der Status vor der Anweisung und die Ausführungszeit dahinter. Ist eine Anweisung fehlgeschlagen, zeigen Sie mit der Maus auf das Statussymbol, um den Fehler zu lesen. Status und Zeit verschwinden, sobald Sie die Anweisung bearbeiten.

Steht der Cursor in einer Unterabfrage, fragt ripgrip, welchen Teil es ausführen soll.

![Auswahl zwischen der Unterabfrage und der ganzen Anweisung](console-choose)

Unter **Einstellungen** > **SQL-Editor** können Sie festlegen, dass ripgrip immer denselben Teil ausführt: die ganze Anweisung, die innerste Abfrage, alles ab dem Cursor oder den ganzen Text.

Um eine Abfrage zu stoppen, klicken Sie auf die quadratische Schaltfläche neben dem grünen Pfeil.

## Ergebnisse

Jedes Ergebnis erscheint in einem eigenen Tab unter der Konsole. Der Tab trägt den Namen der Tabelle. Für einen anderen Namen schreiben Sie einen Kommentar über die Abfrage.

```sql
-- Beste Kunden seit Juli
> SELECT customer_id, sum(total)
> FROM orders
> WHERE created_at >= '2026-07-01'
> GROUP BY customer_id;|>
```

Wenn Sie die Abfrage erneut ausführen, ersetzt das neue Ergebnis das alte. Um ein Ergebnis zu behalten, klicken Sie mit der rechten Maustaste auf seinen Tab und wählen Sie **Tab anheften**. **In neuem Tab öffnen** verschiebt das Ergebnis in einen eigenen Tab, und **Vergleichen mit** vergleicht es mit einem anderen Ergebnis.

Liest eine Abfrage nur aus einer Tabelle und enthält das Ergebnis den Primärschlüssel, können Sie die Zeilen [bearbeiten](editing).

## Ergebnisse unter den Anweisungen
menu: Ausführen > Ergebnisse unter den Anweisungen

Mit dieser Option zeigt ripgrip bis zu 10 Zeilen jedes Ergebnisses unter der Anweisung an. Die Schaltfläche in der Ecke öffnet das Ergebnis stattdessen im Panel.

![Zwei Abfragen, jeweils mit dem Ergebnis darunter](console-below)

## Transaktionen

Bei **Tx: Auto** committet ripgrip jede Anweisung nach der Ausführung. Bei **Tx: Manuell** committen Sie mit dem Häkchensymbol und rollen mit dem Pfeilsymbol daneben zurück. Wenn Sie eine Transaktion offen lassen, erinnert ripgrip Sie daran.

## Sitzung und Schema

Das Standardschema wählen Sie in der Liste oben rechts aus. `USE` und `SET search_path` ändern es ebenfalls.

Klicken Sie auf den Namen der Datenquelle, um die Konsole mit einer anderen Datenquelle oder mit der Sitzung einer anderen Konsole zu verwenden. Konsolen mit derselben Sitzung teilen sich temporäre Tabellen und Transaktionen.

## Parameter

Enthält eine Abfrage `:name`, `?` oder `$1`, fragt ripgrip beim Ausführen nach den Werten. Die Werte der letzten Ausführung sind schon eingetragen.

![Zwei Parameter und die Abfrage mit den eingesetzten Werten](console-parameters)

ripgrip setzt die Anführungszeichen selbst. Um einen Ausdruck wie `now()` einzugeben, aktivieren Sie **SQL**. Wenn Sie eine andere Schreibweise wie `${name}` verwenden, fügen Sie in den Einstellungen ein Beispiel dafür hinzu.

## Abfrageverlauf
menu: Ausführen > Abfrageverlauf
key: history

Der Verlauf listet die Abfragen auf, die Sie auf der Datenquelle ausgeführt haben, die neueste zuerst. Mit {=enter} fügen Sie eine Abfrage in die Konsole ein.

![Frühere Abfragen und eine Vorschau der ausgewählten Abfrage](console-history)

## Ausgabe

Der Tab **Ausgabe** listet die ausgeführten Anweisungen mit der Ausführungszeit, der Anzahl der Zeilen und den Meldungen des Servers auf. Abfragen, die ripgrip selbst sendet, finden Sie im Menü **Ausführen** unter **SQL-Protokoll**.
