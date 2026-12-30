# Änderungen bestätigen und zurücknehmen

## Schreibschutz und Bestätigung
where: Datenquelle > Optionen

**Schreibgeschützt** blockiert alle Änderungen. Bei **Vor Änderungen fragen** wird jede Änderung angezeigt und erst ausgeführt, nachdem Sie sie bestätigt haben. Das Drücken von {=enter} gilt nicht als Bestätigung.

![Die Rückfrage vor einem UPDATE](ask)

Wir empfehlen, für Produktionsdatenbanken eine dieser Optionen zu aktivieren.

## Warnungen vor riskanten Anweisungen
menu: ripgrip > Einstellungen

Vor dem Ausführen der folgenden Anweisungen fragt ripgrip immer nach:

- `UPDATE` und `DELETE` ohne `WHERE`
- Anweisungen, die Daten löschen, zum Beispiel `DROP` und `TRUNCATE`
- Strukturänderungen, die eine große Tabelle sperren

![Die Rückfrage vor dem Löschen einer Tabelle](risk)

Zeigen Sie mit der Maus auf **?**, um Einzelheiten und Alternativen wie `CREATE INDEX CONCURRENTLY` anzuzeigen. Um die Warnungen auszuschalten, deaktivieren Sie in den Einstellungen **Vor riskanten Schemaänderungen fragen**.

: Warnungen vor Sperren gibt es für PostgreSQL, MySQL und SQL Server. Bei anderen Datenbanken warnt ripgrip nur vor Datenverlust. Wenn Sie eine `.sql`-Datei als Ganzes ausführen, werden keine Warnungen angezeigt.

## Ausgeführte Änderungen zurücknehmen
menu: Ausführen > Ausgeführte Änderungen zurücknehmen
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

Wenn Sie eine `UPDATE`- oder `DELETE`-Anweisung ausführen, bewahrt ripgrip die alten Zeilen 7 Tage lang auf. Um die Änderung zurückzunehmen, wählen Sie die Anweisung in der Liste aus, prüfen Sie die Zeilen und stellen Sie sie wieder her.

![Drei Zeilen eines UPDATE, deren alte Stadt wiederhergestellt würde](undo)

Zeilen, die danach noch einmal geändert wurden, werden nur wiederhergestellt, wenn Sie die Option dafür aktivieren.

: Zurücknehmen können Sie einzelne Anweisungen für Tabellen mit Primärschlüssel, bis zu 10.000 Zeilen oder 32 MB. Bei `TRUNCATE`, `DROP` und Zeilen, die über einen Fremdschlüssel gelöscht wurden, ist das nicht möglich. Wenn die alten Zeilen nicht aufbewahrt werden konnten, enthält die Ausgabe eine Meldung.

Die alten Zeilen werden auf Ihrem Computer in einer Datei gespeichert, die nur Sie lesen können. Wenn Sie in den Einstellungen **Alte Zeilen zum Zurücknehmen aufbewahren** deaktivieren, werden die gespeicherten Zeilen gelöscht.
