# Datenbank prüfen
Sucht nach verbreiteten Problemen in der Struktur und liefert zu jedem die passende Anweisung.

where: Rechtsklick auf eine Datenquelle oder Datenbank > Datenbank prüfen
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

![Zwei Fremdschlüssel ohne Index](checkup)

| Liste | Was nicht stimmt |
| --- | --- |
| **Fehlende Indizes** | Zu einem Fremdschlüssel fehlt der Index, beim Löschen und bei Joins wird deshalb die ganze Tabelle gelesen |
| **Unbenutzte Indizes** | Ein Index kostet bei jedem Schreiben Zeit, aber keine Abfrage hat ihn benutzt |
| **Duplikate** | Ein anderer Index beginnt mit denselben Spalten |
| **Kein Primärschlüssel** | Die Zeilen lassen sich nicht unterscheiden |

Wählen Sie eine Zeile aus und klicken Sie auf **Index erstellen…** oder **Index löschen…**. Das SQL sehen Sie, bevor es läuft. Mit **Schreiben nicht blockieren** können andere währenddessen weiterarbeiten.

: Ob ein Index benutzt wird, zählt der Server seit seinem letzten Neustart, und jedes Replikat zählt für sich. Warten Sie einen normalen Monat ab, bevor Sie einen löschen.
