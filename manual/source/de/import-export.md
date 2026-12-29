# Import und Export
Zwischen Datenbank und Datei oder von einer Datenbank direkt in eine andere.

## Zeilen exportieren
where: Knopf mit dem Pfeil, über einer Tabelle oder einem Ergebnis

Wählen Sie Format und Datei. ripgrip schreibt alle Zeilen der Abfrage, nicht nur die geladenen. Zur Wahl stehen CSV, TSV, Excel, JSON, SQL-Inserts, Markdown, HTML und XML.

## Zeilen kopieren

{=secondary-c} kopiert die ausgewählten Zellen für eine Tabellenkalkulation. **Zeilen kopieren als** im Kontextmenü enthält die übrigen Formate, und **Für IN kopieren** macht eine Liste für eine Bedingung daraus:

```sql
('Seoul', 'Lyon', 'Osaka')
```

## Eine Datei importieren
where: Rechtsklick auf eine Tabelle > Datei importieren

ripgrip liest CSV-Dateien und die Tabellenblätter von Excel und LibreOffice. Die Spalten werden nach Namen zugeordnet, was dabei nicht gefunden wurde, tragen Sie nach. Entweder werden alle Zeilen importiert oder keine, und ein Fehler nennt die Zeile.

![Eine CSV-Datei und die Zuordnung ihrer Felder zu den Spalten](import)

Für eine neue Tabelle aus einer Datei wählen Sie im Kontextmenü eines Schemas **Datei als neue Tabelle importieren…**. Namen und Typen kommen aus der Datei.

## Eigene CSV-Formate
menu: Datei > CSV-Formate

Für Dateien mit anderem Trennzeichen, anderen Anführungszeichen oder anderer Kodierung. Das Beispiel darunter zeigt, wie die Datei aussehen wird.

![Ein Format mit Semikolon](csv-formats)

## Eine Tabelle in eine andere Datenbank kopieren
where: Rechtsklick auf eine Tabelle > Tabelle kopieren nach

Das geht auch zwischen verschiedenen Datenbanktypen, zum Beispiel von PostgreSQL nach SQLite. Sie können die Tabelle auch auf die andere Datenquelle ziehen.

Spalten, Primärschlüssel und Indizes kommen mit. Fremdschlüssel, Check-Constraints und Trigger nicht.

Ein Ergebnis kopieren Sie genauso: mit **Tabelle einer Datenquelle…** in seinem Exportmenü.

## Dumps
where: Rechtsklick auf ein Schema oder eine Tabelle > Dump in SQL-Datei

Schreibt eine `.sql`-Datei mit der Struktur, den Zeilen oder beidem. Sind `pg_dump` oder `mysqldump` installiert, kann ripgrip auch diese nehmen. **Backup wiederherstellen…** liest solche Dateien wieder ein, **SQL-Datei ausführen…** führt jedes andere Skript aus.

## Mit verknüpften Zeilen exportieren
where: Rechtsklick auf eine Zeile > Mit verknüpften Zeilen exportieren

Nimmt ein paar Zeilen und alles, was dazugehört, zum Beispiel eine Bestellung mit Kunde, Positionen und Produkten. So lässt sich ein Fehler aus der Produktion auf dem eigenen Rechner nachstellen.

![Eine Bestellung mit Zeilen aus drei weiteren Tabellen](related)

Tabellen mit blassem Häkchen müssen mit, weil andere Zeilen auf sie verweisen. Beim Rest entscheiden Sie. Unter **Werte maskieren** wählen Sie die Spalten, die erfundene Werte bekommen, etwa Namen und E-Mail-Adressen.

: Für PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server und SQLite. ripgrip folgt nur Fremdschlüsseln.
