# Import und Export

## Zeilen exportieren
where: Pfeilsymbol über einer Tabelle oder einem Ergebnis

Wählen Sie ein Format und eine Datei aus. Es werden alle Zeilen der Abfrage exportiert, nicht nur die geladenen. Verfügbar sind die Formate CSV, TSV, Excel, JSON, SQL INSERT, Markdown, HTML und XML.

## Zeilen kopieren

{=secondary-c} kopiert die ausgewählten Zellen in einem Format, das Sie in eine Tabellenkalkulation einfügen können. Für andere Formate klicken Sie mit der rechten Maustaste und wählen Sie **Zeilen kopieren als**. **Für IN kopieren** kopiert die Werte als Liste für eine `IN`-Bedingung:

```sql
('Seoul', 'Lyon', 'Osaka')
```

## Datei importieren
where: Rechtsklick auf eine Tabelle > Datei importieren

Sie können CSV-Dateien und Tabellenblätter aus Excel oder LibreOffice importieren. Spalten mit gleichem Namen werden automatisch zugeordnet. Die übrigen Spalten können Sie selbst zuordnen. Wenn ein Fehler auftritt, werden keine Zeilen importiert, und ripgrip zeigt die Zeile mit dem Fehler an.

![Eine CSV-Datei und die Zuordnung ihrer Felder zu den Spalten der Tabelle](import)

Um aus einer Datei eine neue Tabelle zu erstellen, klicken Sie mit der rechten Maustaste auf ein Schema und wählen Sie **Datei als neue Tabelle importieren**. Die Namen und Typen der Spalten werden anhand der Datei bestimmt.

## CSV-Formate
menu: Datei > CSV-Formate

Sie können Formate mit einem anderen Trennzeichen, anderen Anführungszeichen oder einer anderen Kodierung erstellen. Das Beispiel zeigt das Ergebnis der aktuellen Einstellungen.

![Ein Format mit Semikolon als Trennzeichen](csv-formats)

## Tabelle in eine andere Datenbank kopieren
where: Rechtsklick auf eine Tabelle > Tabelle kopieren nach

Die Datenbanken können verschiedene Typen haben, zum Beispiel PostgreSQL und SQLite. Sie können die Tabelle auch auf die andere Datenquelle ziehen.

Kopiert werden die Spalten, der Primärschlüssel und die Indizes. Fremdschlüssel, Check-Constraints und Trigger werden nicht kopiert.

Um ein Abfrageergebnis zu kopieren, öffnen Sie sein Exportmenü und wählen Sie **Tabelle einer Datenquelle**.

## Dumps
where: Rechtsklick auf ein Schema oder eine Tabelle > Dump in SQL-Datei

Ein Dump speichert die Struktur, die Zeilen oder beides in einer `.sql`-Datei. Wenn `pg_dump` oder `mysqldump` installiert ist, können Sie den Dump damit erstellen. Um einen Dump wiederherzustellen, wählen Sie **Backup wiederherstellen**. Andere Skripte führen Sie mit **SQL-Datei ausführen** aus.

## Mit verknüpften Zeilen exportieren
where: Rechtsklick auf eine Zeile > Mit verknüpften Zeilen exportieren

Der Befehl exportiert die ausgewählten Zeilen zusammen mit den Zeilen, die über Fremdschlüssel mit ihnen verknüpft sind. Bei einer Bestellung sind das der Kunde, die Bestellpositionen und die Produkte. Damit können Sie einen kleinen Teil einer Produktionsdatenbank in eine Testdatenbank kopieren.

![Eine Bestellung mit Zeilen aus drei weiteren Tabellen](related)

Tabellen mit einem blassen Häkchen sind erforderlich, weil andere Zeilen auf sie verweisen. Die übrigen Tabellen können Sie auswählen. Wenn Sie unter **Werte maskieren** Spalten auswählen, werden ihre Werte durch erfundene Namen, E-Mail-Adressen oder andere Daten ersetzt.

: Die Funktion ist für PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server und SQLite verfügbar. Es werden nur Verknüpfungen über Fremdschlüssel berücksichtigt.
