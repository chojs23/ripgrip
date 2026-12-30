# Änderungen bestätigen und zurücknehmen

## Schreibschutz und Bestätigung
where: Datenquelle > Optionen

**Schreibgeschützt** blockiert alle Änderungen. **Vor Änderungen fragen** zeigt jede Änderung an und führt sie erst aus, wenn Sie sie bestätigen. {=enter} gilt nicht als Bestätigung.

![Die Rückfrage vor einem UPDATE](ask)

Für Produktionsdatenbanken empfehlen wir, eine dieser Optionen zu aktivieren.

## Warnungen vor riskanten Anweisungen
menu: ripgrip > Einstellungen

Vor diesen Anweisungen fragt ripgrip nach, unabhängig von den Optionen der Datenquelle:

- `UPDATE` und `DELETE` ohne `WHERE`
- Anweisungen, die Daten löschen, zum Beispiel `DROP` und `TRUNCATE`
- Strukturänderungen, die eine große Tabelle sperren

![Die Rückfrage vor dem Löschen einer Tabelle](risk)

Zeigen Sie mit der Maus auf **?**, um Einzelheiten und Alternativen wie `CREATE INDEX CONCURRENTLY` anzuzeigen. Um die Warnungen auszuschalten, deaktivieren Sie in den Einstellungen **Vor riskanten Schemaänderungen fragen**.

: Warnungen vor Sperren gibt es für PostgreSQL, MySQL und SQL Server. Bei anderen Datenbanken warnt ripgrip nur vor Datenverlust. Beim Ausführen einer ganzen `.sql`-Datei gibt es keine Warnungen.

## Ausgeführte Änderungen zurücknehmen
menu: Ausführen > Ausgeführte Änderungen zurücknehmen
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

ripgrip bewahrt die alten Zeilen einer `UPDATE`- oder `DELETE`-Anweisung 7 Tage lang auf. Wählen Sie die Anweisung in der Liste aus, prüfen Sie die Zeilen und nehmen Sie die Änderung zurück.

![Drei Zeilen eines UPDATE, deren alte Stadt wiederhergestellt würde](undo)

Zeilen, die sich seitdem noch einmal geändert haben, stellt ripgrip nur wieder her, wenn Sie die Option dafür aktivieren.

: Sie können einzelne Anweisungen für Tabellen mit Primärschlüssel zurücknehmen, bis zu 10.000 Zeilen oder 32 MB. Bei `TRUNCATE`, `DROP` und dem Löschen von Zeilen über einen Fremdschlüssel ist das nicht möglich. Konnte ripgrip die alten Zeilen nicht aufbewahren, steht eine Meldung in der Ausgabe.

ripgrip speichert die alten Zeilen auf Ihrem Computer in einer Datei, die nur Sie lesen können. Es löscht sie, wenn Sie in den Einstellungen **Alte Zeilen zum Zurücknehmen aufbewahren** deaktivieren.
