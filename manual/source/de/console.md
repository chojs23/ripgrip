# Abfragekonsole
Eine Konsole ist ein SQL-Text, der zu einer Datenquelle gehört. Er wird beim Tippen gespeichert und ist nach einem Neustart wieder da.

![Eine Konsole nach drei Anweisungen, eine davon mit Fehler](console-ran)

## Ausführen
menu: Ausführen > Ausführen oder übernehmen
key: run

{run} führt die Anweisung am Cursor aus oder das, was ausgewählt ist. Der grüne Rahmen zeigt es schon vorher an.

Danach steht neben jeder ausgeführten Anweisung ein Zeichen und dahinter ihre Laufzeit. Halten Sie den Mauszeiger auf das Zeichen einer fehlgeschlagenen Anweisung, um den Fehler zu lesen. Beides verschwindet, sobald Sie die Anweisung ändern.

In einer Unterabfrage fragt ripgrip, welchen Teil Sie meinen:

![Die Wahl zwischen Unterabfrage und ganzer Anweisung](console-choose)

Unter **Einstellungen** > **SQL-Editor** legen Sie fest, dass immer die ganze Anweisung läuft, die innerste Abfrage, alles ab dem Cursor oder der ganze Text.

Das Quadrat neben dem grünen Pfeil stoppt eine Abfrage.

## Ergebnisse

Jede Abfrage bekommt unten einen eigenen Tab, benannt nach ihrer Tabelle. Mit einem Kommentar über der Abfrage geben Sie ihm einen besseren Namen:

```sql
-- Beste Kunden seit Juli
> SELECT customer_id, sum(total)
> FROM orders
> WHERE created_at >= '2026-07-01'
> GROUP BY customer_id;|>
```

Der nächste Lauf ersetzt die Ergebnisse. Um eines zu behalten, wählen Sie im Kontextmenü seines Tabs **Tab anheften**. **In neuem Tab öffnen** löst es ganz heraus, und **Vergleichen mit…** zeigt die Unterschiede zu einem anderen Ergebnis.

Liest eine Abfrage aus einer einzigen Tabelle und enthält deren Primärschlüssel, können Sie das Ergebnis [bearbeiten](editing).

## Ergebnisse unter den Anweisungen
menu: Ausführen > Ergebnisse unter den Anweisungen

Zeigt bis zu 10 Zeilen jedes Ergebnisses direkt im Text, wie in einem Notebook. Der Knopf in der Ecke schiebt ein Ergebnis ins Panel.

![Zwei Abfragen, jede mit ihrem Ergebnis darunter](console-below)

## Transaktionen

**Tx: Auto** committet jede Anweisung einzeln. Mit **Tx: Manuell** ist nichts endgültig, bis Sie auf das Häkchen klicken. Der Pfeil daneben rollt alles zurück. Lassen Sie eine Transaktion offen, erinnert ripgrip Sie daran.

## Sitzung und Schema

Die Liste oben rechts bestimmt, in welchem Schema Namen ohne Präfix gesucht werden. `USE` und `SET search_path` ändern es ebenfalls.

Ein Klick auf die Datenquelle lässt die Konsole auf einer anderen laufen oder in der Sitzung einer anderen Konsole. Zwei Konsolen in derselben Sitzung teilen sich temporäre Tabellen und Transaktionen.

## Parameter

Bei `:name`, `?` oder `$1` fragt ripgrip nach den Werten. Beim nächsten Mal sind die letzten Werte schon eingetragen.

![Zwei Parameter und die Abfrage mit ihren Werten](console-parameters)

Anführungszeichen setzt ripgrip selbst. Kreuzen Sie **SQL** an, um einen Ausdruck wie `now()` einzusetzen. Für andere Schreibweisen wie `${name}` tragen Sie in den Einstellungen ein Beispiel ein.

## Verlauf
menu: Ausführen > Abfrageverlauf
key: history

Alles, was Sie auf dieser Datenquelle ausgeführt haben, das Neueste zuerst. {=enter} übernimmt eine Abfrage in die Konsole.

![Frühere Abfragen und eine Vorschau der ausgewählten](console-history)

## Ausgabe

Der Tab **Ausgabe** führt jede Anweisung mit Laufzeit, Zeilenzahl und den Meldungen des Servers auf. Im **SQL-Protokoll** (Menü **Ausführen**) stehen auch die Abfragen, die ripgrip selbst schickt.
