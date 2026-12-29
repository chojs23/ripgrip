# Testdaten
Füllt eine Tabelle mit erfundenen Zeilen, die zu ihren Typen und Regeln passen.

where: Rechtsklick auf eine Tabelle > Testdaten erzeugen
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

![Werte für jede Spalte einer Tabelle](test-data)

ripgrip schließt aus dem Namen einer Spalte, was hineingehört: Namen, E-Mail-Adressen, Städte, Datumswerte. Ändern Sie, was nicht stimmt, und legen Sie fest, wie viele Werte NULL sein sollen. Die Namen gibt es auf Englisch und Koreanisch.

Fremdschlüssel verweisen auf vorhandene Zeilen. Füllen Sie also die Kunden vor den Bestellungen. Eindeutige Spalten bleiben eindeutig.

: Bis zu 1.000.000 Zeilen auf einmal, in einer Transaktion. Komplizierte `CHECK`-Regeln und Trigger können die Zeilen ablehnen. Dann kommt keine einzige dazu.
