# Abfragekonsole

In einer Konsole schreiben Sie SQL und führen es aus. Jede Konsole gehört zu einer Datenquelle. Der Text wird automatisch gespeichert.

![Eine Konsole nach drei Anweisungen, eine davon mit Fehler](console-ran)

## Anweisungen ausführen
menu: Ausführen > Ausführen oder übernehmen
key: run

{run} führt die Anweisung am Cursor oder den ausgewählten Text aus. Die Anweisung, die ausgeführt wird, ist grün umrahmt.

Nach der Ausführung wird vor der Anweisung ihr Status und dahinter die Ausführungszeit angezeigt. Wenn eine Anweisung fehlgeschlagen ist, zeigen Sie mit der Maus auf das Statussymbol, um die Fehlermeldung zu lesen. Sobald Sie die Anweisung bearbeiten, werden Status und Ausführungszeit ausgeblendet.

Steht der Cursor in einer Unterabfrage, können Sie auswählen, welcher Teil ausgeführt wird.

![Auswahl zwischen der Unterabfrage und der ganzen Anweisung](console-choose)

Wenn immer derselbe Teil ausgeführt werden soll, legen Sie ihn unter **Einstellungen** > **SQL-Editor** fest. Zur Auswahl stehen die ganze Anweisung, die innerste Abfrage, alles ab dem Cursor und der ganze Text.

Um eine Abfrage zu stoppen, klicken Sie auf die quadratische Schaltfläche neben dem grünen Pfeil.

## Ergebnisse

Das Ergebnis jeder Abfrage wird in einem Tab unter der Konsole geöffnet. Der Tab trägt den Namen der Tabelle. Wenn Sie einen anderen Namen verwenden möchten, schreiben Sie einen Kommentar über die Abfrage.

```sql
-- Beste Kunden seit Juli
> SELECT customer_id, sum(total)
> FROM orders
> WHERE created_at >= '2026-07-01'
> GROUP BY customer_id;|>
```

Wenn Sie die Abfrage erneut ausführen, wird das Ergebnis ersetzt. Um ein Ergebnis zu behalten, klicken Sie mit der rechten Maustaste auf seinen Tab und wählen Sie **Tab anheften**. **In neuem Tab öffnen** verschiebt das Ergebnis in einen eigenen Tab, und **Vergleichen mit** vergleicht es mit einem anderen Ergebnis.

Liest eine Abfrage nur aus einer Tabelle und enthält das Ergebnis den Primärschlüssel, können Sie die Zeilen [bearbeiten](editing).

## Ergebnisse unter den Anweisungen
menu: Ausführen > Ergebnisse unter den Anweisungen

Mit dieser Option werden bis zu 10 Zeilen jedes Ergebnisses direkt unter der Anweisung angezeigt. Um das Ergebnis stattdessen im Panel anzuzeigen, klicken Sie auf die Schaltfläche in der Ecke des Ergebnisses.

![Zwei Abfragen, jeweils mit dem Ergebnis darunter](console-below)

## Transaktionen

Bei **Tx: Auto** wird jede Anweisung sofort committet. Bei **Tx: Manuell** führen Sie den Commit mit dem Häkchensymbol und das Rollback mit dem Pfeilsymbol daneben aus. Wenn eine Transaktion offen bleibt, zeigt ripgrip eine Erinnerung an.

## Sitzung und Schema

Das Standardschema wählen Sie in der Liste oben rechts aus. Es kann auch mit `USE` und `SET search_path` geändert werden.

Klicken Sie auf den Namen der Datenquelle, um die Konsole mit einer anderen Datenquelle oder mit der Sitzung einer anderen Konsole zu verwenden. Konsolen mit derselben Sitzung nutzen dieselben temporären Tabellen und Transaktionen.

## Parameter

Wenn eine Abfrage `:name`, `?` oder `$1` enthält, geben Sie die Werte beim Ausführen ein. Die Werte der letzten Ausführung sind bereits eingetragen.

![Zwei Parameter und die Abfrage mit den eingesetzten Werten](console-parameters)

Anführungszeichen werden automatisch hinzugefügt. Um einen Ausdruck wie `now()` einzugeben, aktivieren Sie **SQL**. Wenn Sie eine andere Schreibweise wie `${name}` verwenden, fügen Sie in den Einstellungen ein Beispiel dafür hinzu.

## Abfrageverlauf
menu: Ausführen > Abfrageverlauf
key: history

Der Verlauf enthält alle Abfragen, die auf der Datenquelle ausgeführt wurden. Die neuesten stehen am Anfang der Liste. Mit {=enter} fügen Sie eine Abfrage in die Konsole ein.

![Frühere Abfragen und eine Vorschau der ausgewählten Abfrage](console-history)

## Ausgabe

Der Tab **Ausgabe** listet die ausgeführten Anweisungen mit der Ausführungszeit, der Anzahl der Zeilen und den Meldungen des Servers auf. Abfragen, die ripgrip selbst sendet, finden Sie im Menü **Ausführen** unter **SQL-Protokoll**.
