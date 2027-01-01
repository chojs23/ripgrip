# Testdaten

where: Rechtsklick auf eine Tabelle > Testdaten erzeugen
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, Oracle, SQLite, DuckDB, ClickHouse

Sie können automatisch erzeugte Testdaten zu einer Tabelle hinzufügen. Die Daten entsprechen den Typen und Constraints der Spalten.

![Die Werte für jede Spalte einer Tabelle](test-data)

Die Art der Werte, zum Beispiel Name, E-Mail-Adresse, Stadt oder Datum, wird automatisch anhand des Spaltennamens ausgewählt. Sie können die Art der Werte und den Prozentsatz der NULL-Werte für jede Spalte ändern. Namen können auf Englisch oder Koreanisch erzeugt werden.

Fremdschlüsselspalten werden mit Werten gefüllt, die in der referenzierten Tabelle vorhanden sind. Ist die referenzierte Tabelle leer, fügen Sie zuerst dort Daten hinzu. In eindeutigen Spalten kommt kein Wert mehrfach vor.

: Sie können bis zu 1.000.000 Zeilen auf einmal hinzufügen. Alle Zeilen werden in einer einzigen Transaktion hinzugefügt. Wenn ein `CHECK`-Constraint oder ein Trigger einen Fehler verursacht, werden daher keine Zeilen hinzugefügt.
