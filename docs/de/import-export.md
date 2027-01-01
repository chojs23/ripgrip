# Import und Export

## Zeilen exportieren
where: Pfeilsymbol unter einer Tabelle oder einem Ergebnis

Sie können eine Tabelle oder ein Abfrageergebnis als Datei speichern. Wählen Sie dazu ein Format und eine Datei aus. Es werden alle Zeilen exportiert, auch solche, die noch nicht geladen wurden.

Unterstützt werden die Formate CSV, TSV, Excel, JSON, SQL INSERT, SQL UPDATE, Markdown, HTML und XML. SQL UPDATE ist für Zeilen einer einzelnen Tabelle verfügbar, die den Primärschlüssel enthalten.

Um mehrere Tabellen zu exportieren, wählen Sie sie im Explorer aus, klicken Sie mit der rechten Maustaste darauf und wählen Sie **Daten exportieren…** aus. Jede Tabelle wird als eigene Datei in dem Ordner gespeichert, den Sie auswählen.

Unter **Optionen** am Ende des Exportmenüs können Sie Spaltennamen, Zeilennummern oder eine `CREATE TABLE`-Anweisung (**Tabellendefinition**) hinzufügen, Zeilen und Spalten vertauschen oder berechnete Spalten auslassen. Für kopierte Zeilen gelten dieselben Optionen.

## Zeilen kopieren

Wählen Sie Zellen aus und drücken Sie {=secondary-c}, um sie in einem Format zu kopieren, das Sie in eine Tabellenkalkulation einfügen können. Für ein anderes Format klicken Sie mit der rechten Maustaste und wählen Sie **Zeilen kopieren als** aus.

Mit **Für IN kopieren** werden die Werte als Liste kopiert, die Sie in einer `IN`-Bedingung verwenden können.

```sql
('Seoul', 'Lyon', 'Osaka')
```

## Datei importieren
where: Rechtsklick auf eine Tabelle > Datei importieren

Sie können Daten aus einer CSV-Datei oder aus einem Tabellenblatt von Excel oder LibreOffice in eine Tabelle importieren. Spalten mit demselben Namen werden automatisch zugeordnet. Die übrigen Spalten können Sie manuell zuordnen.

![Eine CSV-Datei und die Zuordnung ihrer Felder zu den Spalten der Tabelle](import)

Enthält die Datei einen Fehler, wird die Zeilennummer angezeigt. In diesem Fall werden keine Zeilen hinzugefügt.

Um aus einer Datei eine neue Tabelle zu erstellen, klicken Sie mit der rechten Maustaste auf ein Schema und wählen Sie **Datei als neue Tabelle importieren…** aus. Die Namen und Typen der Spalten werden anhand des Dateiinhalts bestimmt.

## CSV-Formate
menu: Datei > CSV-Formate

Sie können CSV-Formate hinzufügen und dafür das Trennzeichen, das Anführungszeichen und die Kodierung festlegen.

![Ein Format mit Semikolon als Trennzeichen](csv-formats)

## Tabelle in eine andere Datenbank kopieren
where: Rechtsklick auf eine Tabelle > Tabelle kopieren nach

Sie können eine Tabelle in eine andere Datenbank kopieren. Die Datenbanken können von unterschiedlichem Typ sein, zum Beispiel PostgreSQL und SQLite. Alternativ können Sie die Tabelle im Explorer auf eine andere Datenquelle ziehen. Wenn Sie mehrere Tabellen auswählen, werden sie zusammen kopiert.

Zusammen mit den Daten werden die Spalten, der Primärschlüssel und die Indizes kopiert. Fremdschlüssel, Check-Constraints und Trigger werden nicht kopiert.

Um ein Abfrageergebnis in eine andere Datenbank zu kopieren, wählen Sie im Exportmenü des Ergebnisses **Tabelle einer Datenquelle…** aus.

## Dumps
where: Rechtsklick auf ein Schema oder eine Tabelle > Dump in SQL-Datei

Sie können die Struktur und die Daten einer Datenbank in einer `.sql`-Datei speichern. Es ist auch möglich, nur die Struktur, nur die Daten oder nur ausgewählte Tabellen zu speichern. Wenn `pg_dump` oder `mysqldump` installiert ist, können Sie den Dump damit erstellen.

Um einen Dump wiederherzustellen, wählen Sie **Backup wiederherstellen…** aus. Für andere SQL-Skripte verwenden Sie **SQL-Datei ausführen…**. Mehrere Dateien werden in der Reihenfolge ihrer Namen ausgeführt.

Um SQL-Dateien in mehreren Datenbanken auszuführen, wählen Sie **Ausführen** > **SQL-Dateien ausführen…** und fügen Sie die Dateien und Datenbanken hinzu. Die Datenbanken werden nacheinander bearbeitet. Um dieselben Dateien und Datenbanken erneut zu verwenden, geben Sie einen Namen ein und klicken Sie auf **Konfiguration speichern**.

## Mit verknüpften Zeilen exportieren
where: Rechtsklick auf eine Zeile > Mit verknüpften Zeilen exportieren

Beim Exportieren ausgewählter Zeilen können Sie auch die Zeilen anderer Tabellen einbeziehen, die über Fremdschlüssel mit ihnen verknüpft sind. Wenn Sie zum Beispiel eine Bestellung auswählen, werden auch der Kunde, die Bestellpositionen und die Produkte exportiert.

![Eine Bestellung mit Zeilen aus drei weiteren Tabellen](related)

Wählen Sie in der Liste die Tabellen aus, die einbezogen werden sollen. Tabellen mit einem blassen Häkchen können nicht ausgeschlossen werden, weil andere Zeilen auf sie verweisen.

Wenn Sie Werte wie Namen oder E-Mail-Adressen nicht exportieren möchten, wählen Sie die Spalten unter **Werte maskieren** aus. Anstelle der echten Werte werden dann erfundene Werte gespeichert.

: Diese Funktion ist für PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, Oracle, SQLite und DuckDB verfügbar. Es werden nur Zeilen einbezogen, die über Fremdschlüssel verknüpft sind.
