# Datenbankprüfung

where: Rechtsklick auf eine Datenquelle oder Datenbank > Datenbank prüfen
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

Die Prüfung findet häufige Probleme mit Indizes und Schlüsseln und erstellt das SQL, das sie behebt.

![Zwei Fremdschlüssel ohne Index](checkup)

| Liste | Problem |
| --- | --- |
| **Fehlende Indizes** | Ein Fremdschlüssel hat keinen Index, deshalb lesen Löschvorgänge und Joins die ganze Tabelle |
| **Unbenutzte Indizes** | Der Index verlangsamt das Schreiben, aber keine Abfrage verwendet ihn |
| **Duplikate** | Ein anderer Index beginnt mit denselben Spalten |
| **Kein Primärschlüssel** | Die Tabelle hat keinen Schlüssel, der ihre Zeilen identifiziert |

Wählen Sie eine Zeile aus und klicken Sie auf **Index erstellen** oder **Index löschen**. ripgrip zeigt das SQL vor dem Ausführen an. Wenn Sie **Schreiben nicht blockieren** aktivieren, können andere Benutzer in die Tabelle schreiben, während die Anweisung läuft.

: Der Server zählt die Nutzung der Indizes ab dem Datum oben rechts, zum Beispiel „Seit 2026-12-01“. MySQL, MariaDB und SQL Server beginnen nach jedem Neustart von vorn. Liegt das Datum noch nicht lange zurück, kann die Liste der unbenutzten Indizes auch Indizes enthalten, die Sie brauchen. Jedes Replikat zählt für sich.
