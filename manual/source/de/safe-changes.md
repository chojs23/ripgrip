# Änderungen bestätigen und zurücknehmen

## Schreibschutz und Bestätigung
where: Datenquelle > Optionen

Um versehentliche Änderungen zu verhindern, können Sie für eine Datenquelle die folgenden Optionen aktivieren. Für Produktionsdatenbanken empfehlen wir, eine der beiden Optionen zu verwenden.

- **Schreibgeschützt** blockiert alle Änderungen.
- **Vor Änderungen fragen** zeigt jede Änderung an und führt sie erst aus, nachdem Sie sie bestätigt haben.

![Die Rückfrage vor einem UPDATE](ask)

Um die Anweisung auszuführen, klicken Sie auf **Ausführen**. Standardmäßig ist **Abbrechen** ausgewählt, damit Sie sie nicht versehentlich ausführen.

## Warnungen vor riskanten Anweisungen
menu: ripgrip > Einstellungen

Unabhängig von den Optionen der Datenquelle wird vor dem Ausführen der folgenden Anweisungen ein Bestätigungsfenster angezeigt:

- `UPDATE` und `DELETE` ohne `WHERE`
- Anweisungen, die Daten löschen, zum Beispiel `DROP` und `TRUNCATE`
- Strukturänderungen, die eine große Tabelle sperren

![Die Rückfrage vor dem Löschen einer Tabelle](risk)

Bewegen Sie den Mauszeiger auf **?**, um Details und Alternativen wie `CREATE INDEX CONCURRENTLY` anzuzeigen. Wenn Sie diese Warnungen nicht sehen möchten, deaktivieren Sie in den Einstellungen die Option **Vor riskanten Schemaänderungen fragen**.

: Warnungen vor Sperren werden nur für PostgreSQL, MySQL und SQL Server angezeigt. Bei anderen Datenbanken erscheint nur dann eine Warnung, wenn Daten gelöscht würden. Beim Ausführen einer ganzen `.sql`-Datei werden keine Warnungen angezeigt.

## Ausgeführte Änderungen zurücknehmen
menu: Ausführen > Ausgeführte Änderungen zurücknehmen
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

Sie können `UPDATE`- und `DELETE`-Anweisungen zurücknehmen, die bereits ausgeführt wurden. Die vorherigen Zeilen werden 7 Tage lang aufbewahrt. Wählen Sie die Anweisung in der Liste aus, prüfen Sie die Zeilen und nehmen Sie die Änderung zurück.

![Drei Zeilen eines UPDATE, deren alte Stadt wiederhergestellt würde](undo)

Zeilen, die danach erneut geändert wurden, werden nicht wiederhergestellt. Wenn Sie auch diese Zeilen wiederherstellen möchten, aktivieren Sie die entsprechende Option.

: Nur einzelne Anweisungen für Tabellen mit Primärschlüssel können zurückgenommen werden. Es werden bis zu 10.000 Zeilen oder 32 MB aufbewahrt. `TRUNCATE`, `DROP` und das Löschen von Zeilen über einen Fremdschlüssel lassen sich nicht zurücknehmen. Konnten die vorherigen Zeilen nicht aufbewahrt werden, wird in der Ausgabe eine Meldung angezeigt.

Die vorherigen Zeilen werden auf Ihrem Computer in einer Datei gespeichert, die nur Sie lesen können. Wenn Sie in den Einstellungen **Alte Zeilen zum Zurücknehmen aufbewahren** deaktivieren, werden die gespeicherten Zeilen gelöscht.
