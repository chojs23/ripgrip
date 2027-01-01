# Datenquellen

Eine Datenquelle enthält die Angaben, die für die Verbindung zu einer Datenbank erforderlich sind, zum Beispiel die Adresse, den Benutzer und die Verbindungsoptionen. Bevor Sie mit einer Datenbank arbeiten können, müssen Sie eine Datenquelle für sie hinzufügen.

![Das Fenster mit allen Datenquellen, Seite „Allgemein“](source-general)

## Datenquelle hinzufügen
menu: Datei > Datenquellen
key: sources

1. Klicken Sie auf **+** und wählen Sie den Datenbanktyp aus.
2. Geben Sie die Verbindungsdaten ein. Wenn Sie eine Verbindungs-URL in das Feld **URL** einfügen, werden die übrigen Felder automatisch ausgefüllt. Auch JDBC-URLs und `mongodb+srv`-URLs werden unterstützt.
3. Klicken Sie auf **Verbindung testen**, um die Verbindung zu prüfen, und anschließend auf **OK**.

Um eine Verbindung über einen Unix-Socket herzustellen, geben Sie dessen Pfad unter **Host** ein, zum Beispiel `/tmp` für PostgreSQL oder `/tmp/mysql.sock` für MySQL.

Passwörter werden im Passwortspeicher des Betriebssystems abgelegt: unter macOS im Schlüsselbund, unter Windows in der Anmeldeinformationsverwaltung und unter Linux in GNOME Keyring oder KWallet. Wenn Sie **Passwörter im Schlüsselbund des Systems speichern** deaktivieren, müssen Sie das Passwort nach jedem Start von ripgrip neu eingeben.

Ist für eine Datenquelle mit PostgreSQL, CockroachDB oder Redshift kein Passwort gespeichert, wird das Passwort aus `~/.pgpass` verwendet.

Sie können jeder Datenquelle eine Farbe zuweisen. Alle Elemente, die zu der Datenquelle gehören, werden mit dieser Farbe gekennzeichnet.

## SSH und TLS

Wenn die Datenbank nur über einen anderen Server erreichbar ist, geben Sie diesen Server unter **SSH-Server** ein. Für die Verbindung werden die Schlüssel, der Agent und die Datei `~/.ssh/config` des Befehls `ssh` verwendet. Wenn Sie das Feld für den SSH-Port oder den lokalen Port leer lassen, wird der Port automatisch ausgewählt.

![Die Seite „SSH/TLS“](source-ssh)

Wenn Sie zum ersten Mal eine Verbindung zu einem SSH-Server herstellen, wird der Fingerabdruck seines Schlüssels angezeigt. Prüfen Sie den Fingerabdruck und klicken Sie auf **Verbinden**. Der Schlüssel wird dann in `~/.ssh/known_hosts` gespeichert.

Unter **TLS** legen Sie fest, wie die Verbindung verschlüsselt wird und ob das Zertifikat des Servers geprüft wird. Bei Bedarf können Sie ein CA-Zertifikat, ein Clientzertifikat und einen Clientschlüssel angeben. Clientschlüssel mit Passphrase werden nicht unterstützt.

## Optionen

Auf der Seite „Optionen“ können Sie für jede Datenquelle die folgenden Einstellungen festlegen.

![Die Seite „Optionen“](source-options)

| Option | Beschreibung |
| --- | --- |
| **Schreibgeschützt** | Blockiert alle Anweisungen, die Daten oder die Struktur ändern |
| **Vor Änderungen fragen** | Zeigt Anweisungen, die etwas ändern, zuerst an und führt sie erst nach Ihrer Bestätigung aus |
| **Transaktionen** | Legt fest, ob jede Anweisung automatisch committet wird oder ob Sie selbst committen |
| **Isolationsstufe** | Die Isolationsstufe für neue Sitzungen |
| **Zeitlimit für Verbindung** | Wartezeit bei einem Server, der nicht antwortet |
| **Struktur** | Legt fest, wann Spalten und Indizes geladen werden. Bei **Zuerst nur Namen** werden sie geladen, wenn eine Tabelle verwendet wird. Bei **Automatisch** gilt das für Datenbanken mit mehr als 5.000 Tabellen oder 500 MongoDB-Collections |
| **Datenbanken**, **Schemas** | Die zu ladenden Namen, zum Beispiel `app_*, public`. `-*_old` schließt Namen aus |
| **Zeitlimit** | Abfragen, die länger dauern, werden gestoppt. Das Zeitlimit gilt nicht für Exporte und Importe |
| **Verbindung halten** | Sendet in regelmäßigen Abständen eine Abfrage, damit Firewalls die Verbindung nicht trennen |
| **Automatisch trennen** | Trennt Verbindungen, die für die angegebene Zeit nicht verwendet wurden |
| **Zeitzone** | Zeitzone, in der Zeiten angezeigt werden |
| **Start-SQL** | SQL, das zu Beginn jeder Sitzung ausgeführt wird, zum Beispiel `SET ROLE reader` |

: Wenn Sie Änderungen vollständig ausschließen möchten, melden Sie sich mit einem Datenbankbenutzer ohne Schreibrechte an. Das Start-SQL wird unverschlüsselt gespeichert. Geben Sie dort deshalb keine Passwörter ein.

## Mehrere Datenbanken auf einem Server

Wenn ein Server mit PostgreSQL oder SQL Server mehrere Datenbanken enthält, benötigen Sie dafür nur eine Datenquelle. Anschließend können Sie die [Datenbanken auswählen](explorer#choose-schemas), die im Explorer angezeigt werden sollen.

## Mehrere Datenquellen gemeinsam abfragen
where: + > Mehrere Datenquellen
for: SQL-Datenbanken, nur Lesezugriff

Sie können Tabellen aus verschiedenen Datenquellen in einer einzigen Abfrage verwenden. Klicken Sie dazu auf **+**, wählen Sie **Mehrere Datenquellen** aus und fügen Sie die Datenquellen hinzu. Führen Sie die Abfrage dann in einer Konsole der neuen Datenquelle aus.

```sql
> SELECT c.name, l.level
> FROM shop.customers c
>   JOIN crm.levels l ON l.customer = c.id;|>
```

![Eine verbundene Datenquelle namens „all“ und eine Abfrage über zwei Datenbanken](joined)

Geben Sie vor dem Tabellennamen den Namen der Datenquelle an. Ist bei einer MySQL-Datenquelle keine Datenbank festgelegt, geben Sie zusätzlich den Namen der Datenbank an, zum Beispiel `crm.db.table`.

: Bedingungen, die sich auf eine einzelne Tabelle beziehen, werden vom Server dieser Tabelle ausgewertet. Aus jeder Tabelle werden bis zu 2.000.000 Zeilen gelesen. Dezimalzahlen werden in Gleitkommazahlen umgewandelt.

## SQL-Dateien als Datenquelle
where: + > DDL-Datenquelle
for: SQL-Datenbanken

Sie können die Tabellen, die durch SQL-Dateien erstellt werden, ohne Datenbank anzeigen, zum Beispiel die Migrationsdateien eines Projekts.

1. Klicken Sie auf **+**, wählen Sie **DDL-Datenquelle** aus und wählen Sie den Datenbanktyp aus, für den die Dateien geschrieben sind.
2. Klicken Sie auf **Ordner hinzufügen…** oder **Dateien hinzufügen…** und wählen Sie die SQL-Dateien aus.

![Eine Tabelle aus Migrationsdateien und die Anweisung, mit der sie erstellt wird](ddl-data-source)

Doppelklicken Sie auf eine Tabelle, um die Datei an der Anweisung zu öffnen, mit der die Tabelle erstellt wird. Wenn eine Datei geändert wird, wird auch der Explorer aktualisiert.

Um ein Schema einer Datenbank in SQL-Dateien zu speichern, klicken Sie mit der rechten Maustaste auf das Schema und wählen Sie **Dump in DDL-Datenquelle…** aus. Später können Sie das Schema mit den Dateien [vergleichen](compare#structure) und die Dateien aktualisieren.

: Die Dateien werden in der Reihenfolge ihrer Namen gelesen, zum Beispiel `V2` vor `V10`. Dateien über 20 MB werden übersprungen.

## Datenbanken in AWS
where: + > In AWS-Konto suchen

Sie können Ihr AWS-Konto nach Datenbanken von RDS, Aurora, ElastiCache und DynamoDB durchsuchen und diese als Datenquellen hinzufügen.

1. Wählen Sie ein AWS-Profil und die Regionen aus, die durchsucht werden sollen.
2. Wählen Sie in der Liste die Datenbanken aus, die Sie hinzufügen möchten.

Passwörter und SSH-Server müssen Sie selbst eingeben.

## Verbindungen importieren
where: + > Verbindungen importieren

Sie können die Verbindungen von DBeaver und TablePlus sowie die Datenbanken einer Docker-Compose-Datei importieren.

1. Klicken Sie auf **+** und wählen Sie **Verbindungen importieren…** aus. Die Verbindungen von DBeaver und TablePlus auf diesem Computer werden aufgelistet.
2. Um aus einer Datei zu importieren, klicken Sie auf **Datei auswählen…** und wählen Sie `data-sources.json` von DBeaver, `Connections.plist` von TablePlus oder eine Docker-Compose-Datei aus.
3. Wählen Sie die Verbindungen aus, die Sie importieren möchten, und klicken Sie auf **Importieren**.

![Verbindungen aus DBeaver und einer Docker-Compose-Datei](import-connections)

Die Passwörter von DBeaver und Docker Compose werden mit importiert. Für Verbindungen von TablePlus müssen Sie die Passwörter selbst eingeben.

## Verbindung trennen
where: Rechtsklick auf eine Datenquelle > Trennen
key: explorer.disconnect

Verbundene Datenquellen sind im Explorer mit einem grünen Punkt gekennzeichnet. Sie können alle Verbindungen einer Datenquelle trennen. Offene Transaktionen werden zurückgerollt.

## Ordner und Reihenfolge

Datenquellen lassen sich in Ordnern organisieren. Klicken Sie im Explorer auf die Schaltfläche **+**, um einen Ordner zu erstellen, und ziehen Sie die Datenquellen dann in den Ordner. Um die Reihenfolge zu ändern, ziehen Sie eine Datenquelle nach oben oder unten.

Sie können die Einstellungen einer Datenquelle auch an andere Personen weitergeben. Wählen Sie dazu die Datenquelle aus und drücken Sie {=secondary-c}. Wenn die andere Person den kopierten Text in ihren Explorer einfügt, wird dort die gleiche Datenquelle hinzugefügt. Das Passwort wird nicht mitkopiert.
