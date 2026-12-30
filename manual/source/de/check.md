# Datenbankprüfung

where: Rechtsklick auf eine Datenquelle oder Datenbank > Datenbank prüfen
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

Die Prüfung findet häufige Probleme mit Indizes und Schlüsseln und erstellt das SQL, mit dem sie behoben werden.

![Zwei Fremdschlüssel ohne Index](checkup)

| Liste | Problem |
| --- | --- |
| **Fehlende Indizes** | Ein Fremdschlüssel hat keinen Index, sodass beim Löschen und bei Joins die ganze Tabelle gelesen wird |
| **Unbenutzte Indizes** | Der Index verlangsamt das Schreiben, wird aber von keiner Abfrage verwendet |
| **Duplikate** | Ein anderer Index beginnt mit denselben Spalten |
| **Kein Primärschlüssel** | Die Zeilen der Tabelle können nicht eindeutig bestimmt werden |

Wählen Sie eine Zeile aus und klicken Sie auf **Index erstellen** oder **Index löschen**. ripgrip zeigt das SQL an, bevor es ausgeführt wird. Wenn Sie **Schreiben nicht blockieren** aktivieren, können andere Benutzer während der Ausführung in die Tabelle schreiben.

: Die Verwendung der Indizes wird ab dem letzten Neustart des Servers gezählt, und zwar auf jedem Replikat getrennt. Wenn der Server erst vor Kurzem neu gestartet wurde, kann auch ein benötigter Index als unbenutzt aufgeführt sein.
