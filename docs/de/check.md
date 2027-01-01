# Datenbankprüfung

where: Rechtsklick auf eine Datenquelle oder Datenbank > Datenbank prüfen
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, Oracle, SQLite

Mit der Datenbankprüfung finden Sie häufige Probleme mit Indizes und Schlüsseln und erstellen das SQL, mit dem sie behoben werden.

![Zwei Fremdschlüssel ohne Index](checkup)

| Liste | Problem |
| --- | --- |
| **Fehlende Indizes** | Ein Fremdschlüssel hat keinen Index. Bei Löschvorgängen und Joins wird die ganze Tabelle gelesen |
| **Unbenutzte Indizes** | Der Index wird von keiner Abfrage verwendet. Er verlangsamt nur das Schreiben |
| **Duplikate** | Ein anderer Index beginnt mit denselben Spalten |
| **Kein Primärschlüssel** | Die Tabelle hat keinen Schlüssel, der ihre Zeilen eindeutig identifiziert |

Wählen Sie einen Eintrag aus und klicken Sie auf **Index erstellen…** oder **Index löschen…**, um das SQL anzuzeigen, das ausgeführt wird. Wenn Sie **Schreiben nicht blockieren** aktivieren, können andere Benutzer in die Tabelle schreiben, während die Anweisung ausgeführt wird.

: Die Liste **Unbenutzte Indizes** basiert auf der Nutzungsstatistik des Servers. Das Datum oben rechts, zum Beispiel „Seit 2026-12-01“, gibt an, seit wann der Server die Nutzung zählt. Liegt dieses Datum noch nicht lange zurück, kann die Liste auch Indizes enthalten, die benötigt werden. Bei MySQL, MariaDB und SQL Server wird die Statistik bei jedem Neustart des Servers zurückgesetzt. Die Nutzung auf Replikaten wird separat gezählt.
