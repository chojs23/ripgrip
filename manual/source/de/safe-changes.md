# Sicher ändern
Was Sie davor schützt, das Falsche zu ändern, und was hilft, wenn es doch passiert ist.

## Schreibschutz und Rückfragen
where: Datenquelle > Optionen

**Schreibgeschützt** lässt nichts durch. **Vor Änderungen fragen** zeigt, was gleich passiert, und {=enter} bestätigt es nicht aus Versehen.

![Die Rückfrage vor einem UPDATE](ask)

Für eine Produktionsdatenbank lohnt sich eins von beiden.

## Warnung vor riskanten Anweisungen
menu: ripgrip > Einstellungen

Unabhängig von der Datenquelle fragt ripgrip nach bei:

- einem `UPDATE` oder `DELETE` ohne `WHERE`
- einer Anweisung, bei der Daten verloren gehen, etwa `DROP` oder `TRUNCATE`
- einer Strukturänderung, die eine große Tabelle für andere sperren würde

![Die Rückfrage, bevor eine Tabelle gelöscht wird](risk)

Hinter dem **?** steht mehr, zum Beispiel, dass `CREATE INDEX CONCURRENTLY` niemanden blockieren würde. Ausschalten lässt sich das in den Einstellungen mit **Vor riskanten Schemaänderungen fragen**.

: Die Sperren sind für PostgreSQL, MySQL und SQL Server bekannt. Bei den anderen warnt ripgrip nur vor Datenverlust. Eine `.sql`-Datei, die als Ganzes läuft, fragt nicht nach.

## Ausgeführte Änderungen zurücknehmen
menu: Ausführen > Ausgeführte Änderungen zurücknehmen
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

Wenn Sie ein `UPDATE` oder `DELETE` ausführen, hebt ripgrip die alten Zeilen 7 Tage lang auf. Wählen Sie die Anweisung aus der Liste, sehen Sie sich die Zeilen an und schreiben Sie sie zurück.

![Drei Zeilen eines UPDATE, die ihre alte Stadt zurückbekämen](undo)

Hat sich eine Zeile seitdem noch einmal geändert, weist ripgrip darauf hin und lässt sie aus, solange Sie sie nicht ankreuzen.

: Das geht mit einzelnen Anweisungen auf Tabellen mit Primärschlüssel, bis 10.000 Zeilen oder 32 MB. Nicht mit `TRUNCATE`, `DROP` und Zeilen, die ein Fremdschlüssel mitlöscht. Werden Zeilen nicht aufgehoben, steht das in der Ausgabe.

Die alten Zeilen liegen in einer Datei auf Ihrem Rechner, die nur Sie lesen können. **Alte Zeilen zum Zurücknehmen aufbewahren** in den Einstellungen schaltet das ab und löscht sie.
