# Abfragekonsole

Eine Konsole ist ein Editor, in dem Sie SQL schreiben und ausführen. Jede Konsole gehört zu einer Datenquelle. Der Text wird automatisch gespeichert. Um eine Konsole umzubenennen, klicken Sie im Explorer mit der rechten Maustaste darauf und wählen Sie **Umbenennen…** aus.

![Eine Konsole nach drei Anweisungen, eine davon mit Fehler](console-ran)

## Anweisungen ausführen
menu: Ausführen > Ausführen oder übernehmen
key: run

Drücken Sie {run}, um die Anweisung am Cursor auszuführen. Wenn Sie Text ausgewählt haben, wird nur die Auswahl ausgeführt. Die Anweisung, die ausgeführt wird, ist mit einem grünen Rahmen markiert.

Nach der Ausführung wird vor der Anweisung der Status und dahinter die Ausführungszeit angezeigt. Ist ein Fehler aufgetreten, bewegen Sie den Mauszeiger auf das Statussymbol, um die Fehlermeldung zu lesen.

Befindet sich der Cursor in einer Unterabfrage, können Sie auswählen, ob die Unterabfrage oder die ganze Anweisung ausgeführt werden soll.

![Auswahl zwischen der Unterabfrage und der ganzen Anweisung](console-choose)

Wenn immer derselbe Teil ausgeführt werden soll, öffnen Sie **Einstellungen** > **SQL-Editor** und wählen Sie eine der folgenden Optionen aus:

- Die ganze Anweisung am Cursor
- Die innerste Abfrage am Cursor
- Alles ab der Anweisung am Cursor bis zum Ende
- Der ganze Text

Um eine laufende Abfrage zu stoppen, klicken Sie auf die quadratische Schaltfläche neben **Ausführen**.

## Ergebnisse

Abfrageergebnisse werden in Tabs unter der Konsole angezeigt. Standardmäßig erhält ein Tab den Namen der Tabelle. Wenn Sie über die Abfrage einen Kommentar schreiben, wird stattdessen der Kommentar als Name verwendet.

```sql
-- Beste Kunden seit Juli
> SELECT customer_id, sum(total)
> FROM orders
> WHERE created_at >= '2026-07-01'
> GROUP BY customer_id;|>
```

Wenn Sie die Abfrage erneut ausführen, wird das vorherige Ergebnis durch das neue ersetzt. Klicken Sie mit der rechten Maustaste auf den Tab eines Ergebnisses, um die folgenden Befehle zu verwenden:

- **Tab anheften**: Das Ergebnis bleibt erhalten, wenn Sie die Abfrage erneut ausführen.
- **In neuem Tab öffnen**: Das Ergebnis wird in einen eigenen Tab verschoben.
- **Vergleichen mit…**: Das Ergebnis wird mit einem anderen Ergebnis verglichen.

Stammt das Ergebnis aus einer einzigen Tabelle und enthält es den Primärschlüssel, können Sie die Daten direkt im Ergebnis [bearbeiten](editing).

Um die Abfrage eines Ergebnisses anzuzeigen, klicken Sie in der Symbolleiste auf **Abfrage anzeigen**. Sie können die Abfrage kopieren oder mit **Zur Abfrage** in der Konsole aufrufen.

## Ergebnisse unter den Anweisungen
menu: Ausführen > Ergebnisse unter den Anweisungen

Wenn Sie diese Option aktivieren, werden bis zu 10 Zeilen jedes Ergebnisses direkt unter der Anweisung angezeigt. Um das Ergebnis im Panel anzuzeigen, klicken Sie auf die Schaltfläche in der Ecke des Ergebnisses.

![Zwei Abfragen, jeweils mit dem Ergebnis darunter](console-below)

## Transaktionen

Standardmäßig ist **Tx: Auto** ausgewählt. Dabei wird jede Anweisung nach der Ausführung committet. Wenn Sie mehrere Anweisungen in einer Transaktion ausführen möchten, wählen Sie **Tx: Manuell** aus. Anschließend können Sie die Transaktion mit dem Häkchensymbol committen oder mit dem Pfeilsymbol daneben zurückrollen. Die Isolationsstufe wählen Sie in derselben Liste aus.

Schlägt in PostgreSQL eine Anweisung fehl, wird nur diese Anweisung zurückgerollt und Sie können die Transaktion fortsetzen.

Bleibt eine Transaktion längere Zeit offen, wird eine Benachrichtigung angezeigt. Wenn Sie eine Konsole mit einer offenen Transaktion schließen, wird die Transaktion zurückgerollt.

## Sitzung und Schema

Das Standardschema wählen Sie in der Liste unten rechts im Editor aus. Es ändert sich auch, wenn Sie `USE` oder `SET search_path` ausführen.

Um die Konsole mit einer anderen Datenquelle zu verwenden, klicken Sie auf den Namen der Datenquelle. Dort können Sie auch die Sitzung einer anderen Konsole auswählen. Konsolen mit derselben Sitzung teilen sich temporäre Tabellen und Transaktionen.

## Parameter

Enthält eine Abfrage Parameter wie `:name`, `?` oder `$1`, wird beim Ausführen ein Fenster geöffnet, in dem Sie die Werte eingeben.

![Zwei Parameter und die Abfrage mit den eingesetzten Werten](console-parameters)

Anführungszeichen werden automatisch ergänzt. Wenn Sie einen SQL-Ausdruck wie `now()` eingeben möchten, aktivieren Sie **SQL**. Um Parameter in einem anderen Format wie `${name}` zu verwenden, fügen Sie in den Einstellungen ein Beispiel für das Format hinzu.

## Abfrageverlauf
menu: Ausführen > Abfrageverlauf
key: history

Im Abfrageverlauf finden Sie die Abfragen, die Sie auf einer Datenquelle ausgeführt haben. Die neueste Abfrage steht an erster Stelle. Wählen Sie eine Abfrage aus und drücken Sie {=enter}, um sie in die Konsole einzufügen, oder {=shift-delete}, um sie aus dem Verlauf zu löschen.

![Frühere Abfragen und eine Vorschau der ausgewählten Abfrage](console-history)

## Ausgabe

Auf dem Tab **Ausgabe** werden die ausgeführten Anweisungen mit Ausführungszeit, Anzahl der Zeilen und Meldungen des Servers angezeigt. Wenn Sie auch die Abfragen sehen möchten, die ripgrip intern ausführt, wählen Sie im Menü **Ausführen** den Befehl **SQL-Protokoll** aus.
