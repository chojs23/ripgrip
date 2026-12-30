# Import und Export

## Zeilen exportieren
where: Pfeilsymbol über einer Tabelle oder einem Ergebnis

Wählen Sie ein Format und eine Datei aus. ripgrip exportiert alle Zeilen der Abfrage, auch die noch nicht geladenen. Die Formate sind CSV, TSV, Excel, JSON, SQL INSERT, Markdown, HTML und XML.

## Zeilen kopieren

{=secondary-c} kopiert die ausgewählten Zellen in einem Format, das Sie in eine Tabellenkalkulation einfügen können. Für andere Formate klicken Sie mit der rechten Maustaste und wählen Sie **Zeilen kopieren als**. **Für IN kopieren** kopiert die Werte als Liste für eine `IN`-Bedingung:

```sql
('Seoul', 'Lyon', 'Osaka')
```

## Datei importieren
where: Rechtsklick auf eine Tabelle > Datei importieren

Sie können CSV-Dateien und Tabellenblätter aus Excel oder LibreOffice importieren. ripgrip ordnet Spalten mit gleichem Namen einander zu, die übrigen können Sie selbst zuordnen. Enthält eine Zeile einen Fehler, zeigt ripgrip sie an und importiert nichts.

![Eine CSV-Datei und die Zuordnung ihrer Felder zu den Spalten der Tabelle](import)

Um aus einer Datei eine neue Tabelle zu erstellen, klicken Sie mit der rechten Maustaste auf ein Schema und wählen Sie **Datei als neue Tabelle importieren**. Die Namen und Typen der Spalten entnimmt ripgrip der Datei.

## CSV-Formate
menu: Datei > CSV-Formate

Sie können Formate mit einem anderen Trennzeichen, anderen Anführungszeichen oder einer anderen Kodierung erstellen. Das Beispiel zeigt das Ergebnis der aktuellen Einstellungen.

![Ein Format mit Semikolon als Trennzeichen](csv-formats)

## Tabelle in eine andere Datenbank kopieren
where: Rechtsklick auf eine Tabelle > Tabelle kopieren nach

Die Datenbanken können verschiedene Typen haben, zum Beispiel PostgreSQL und SQLite. Sie können die Tabelle auch auf die andere Datenquelle ziehen.

ripgrip kopiert die Spalten, den Primärschlüssel und die Indizes. Fremdschlüssel, Check-Constraints und Trigger kopiert es nicht.

Um ein Abfrageergebnis zu kopieren, öffnen Sie sein Exportmenü und wählen Sie **Tabelle einer Datenquelle**.

## Dumps
where: Rechtsklick auf ein Schema oder eine Tabelle > Dump in SQL-Datei

Ein Dump speichert die Struktur, die Zeilen oder beides in einer `.sql`-Datei. Wenn Sie `pg_dump` oder `mysqldump` installiert haben, können Sie den Dump damit erstellen. Um einen Dump wiederherzustellen, wählen Sie **Backup wiederherstellen**. Andere Skripte führen Sie mit **SQL-Datei ausführen** aus.

## Mit verknüpften Zeilen exportieren
where: Rechtsklick auf eine Zeile > Mit verknüpften Zeilen exportieren

Der Befehl exportiert die ausgewählten Zeilen zusammen mit den Zeilen, die über Fremdschlüssel mit ihnen verknüpft sind. Bei einer Bestellung sind das der Kunde, die Bestellpositionen und die Produkte. Damit können Sie einen kleinen Teil einer Produktionsdatenbank in eine Testdatenbank kopieren.

![Eine Bestellung mit Zeilen aus drei weiteren Tabellen](related)

Tabellen mit einem blassen Häkchen können Sie nicht weglassen, weil andere Zeilen auf sie verweisen. Die übrigen Tabellen können Sie auswählen. In den Spalten unter **Werte maskieren** ersetzt ripgrip die Werte durch erfundene Namen, E-Mail-Adressen oder andere Daten.

: Die Funktion gibt es für PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server und SQLite. ripgrip folgt nur Fremdschlüsseln.
