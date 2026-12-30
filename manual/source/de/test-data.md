# Testdaten

where: Rechtsklick auf eine Tabelle > Testdaten erzeugen
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

Sie können eine Tabelle mit erzeugten Zeilen füllen, die zu den Spaltentypen und Constraints der Tabelle passen.

![Die Werte für jede Spalte einer Tabelle](test-data)

ripgrip wählt die Art der Werte anhand des Spaltennamens aus, zum Beispiel Namen, E-Mail-Adressen, Städte oder Datumsangaben. Sie können die Art für jede Spalte ändern und den Anteil der NULL-Werte in Prozent festlegen. Namen sind auf Englisch und Koreanisch verfügbar.

Fremdschlüssel erhalten Werte aus vorhandenen Zeilen. Füllen Sie deshalb zuerst die Tabelle, auf die sie verweisen. In eindeutigen Spalten wiederholt ripgrip keine Werte.

: Sie können in einer Transaktion bis zu 1.000.000 Zeilen hinzufügen. Lehnt ein `CHECK`-Constraint oder ein Trigger eine Zeile ab, fügt ripgrip keine Zeilen hinzu.
