# Datenquellen

Eine Datenquelle enthält die Angaben, die für die Verbindung zu einer Datenbank erforderlich sind, zum Beispiel die Adresse, den Benutzer und die Verbindungsoptionen. Bevor Sie mit einer Datenbank arbeiten können, müssen Sie eine Datenquelle für sie hinzufügen.

![Das Fenster mit allen Datenquellen, Seite „Allgemein“](source-general)

## Datenquelle hinzufügen
menu: Datei > Datenquellen
key: sources

1. Klicken Sie auf **+** und wählen Sie den Datenbanktyp aus.
2. Geben Sie die Verbindungsdaten ein. Wenn Sie eine Verbindungs-URL in das Feld **URL** einfügen, werden die übrigen Felder automatisch ausgefüllt. Auch JDBC-URLs und `mongodb+srv`-URLs werden unterstützt.
3. Klicken Sie auf **Verbindung testen**, um die Verbindung zu prüfen, und anschließend auf **OK**.

Passwörter werden im Passwortspeicher des Betriebssystems abgelegt: unter macOS im Schlüsselbund, unter Windows in der Anmeldeinformationsverwaltung und unter Linux in GNOME Keyring oder KWallet. Wenn Sie **Passwörter im Schlüsselbund des Systems speichern** deaktivieren, müssen Sie das Passwort nach jedem Start von ripgrip neu eingeben.

Sie können jeder Datenquelle eine Farbe zuweisen. Alle Elemente, die zu der Datenquelle gehören, werden mit dieser Farbe gekennzeichnet. So können Sie zum Beispiel Rot für eine Produktionsdatenbank verwenden, um sie von einer Testdatenbank zu unterscheiden.

## SSH und TLS

Wenn die Datenbank nur über einen anderen Server erreichbar ist, geben Sie diesen Server unter **SSH-Server** ein. Für die Verbindung werden die Schlüssel, der Agent und die Datei `~/.ssh/config` des Befehls `ssh` verwendet. Wenn Sie das Feld für den SSH-Port oder den lokalen Port leer lassen, wird der Port automatisch ausgewählt.

![Die Seite „SSH/TLS“](source-ssh)

Eine Verbindung ist nur zu SSH-Servern möglich, deren Hostschlüssel bekannt ist. Ist der Hostschlüssel noch nicht bekannt, stellen Sie zuerst einmal in einem Terminal mit `ssh` eine Verbindung zu dem Server her.

Unter **TLS** legen Sie fest, wie die Verbindung verschlüsselt wird und ob das Zertifikat des Servers geprüft wird. Bei Bedarf können Sie ein CA-Zertifikat, ein Clientzertifikat und einen Clientschlüssel angeben. Clientschlüssel mit Passphrase werden nicht unterstützt.

## Optionen

Auf der Seite „Optionen“ können Sie für jede Datenquelle die folgenden Einstellungen festlegen.

![Die Seite „Optionen“](source-options)

| Option | Beschreibung |
| --- | --- |
| **Schreibgeschützt** | Blockiert alle Anweisungen, die Daten oder die Struktur ändern |
| **Vor Änderungen fragen** | Zeigt Anweisungen, die etwas ändern, zuerst an und führt sie erst nach Ihrer Bestätigung aus |
| **Transaktionen** | Legt fest, ob jede Anweisung automatisch committet wird oder ob Sie selbst committen |
| **Zeitlimit für Verbindung** | Wartezeit bei einem Server, der nicht antwortet |
| **Zeitlimit** | Abfragen, die länger dauern, werden gestoppt. Das Zeitlimit gilt nicht für Exporte und Importe |
| **Verbindung halten** | Sendet in regelmäßigen Abständen eine Abfrage, damit Firewalls die Verbindung nicht trennen |
| **Automatisch trennen** | Trennt Verbindungen, die für die angegebene Zeit nicht verwendet wurden |
| **Zeitzone** | Zeitzone, in der Zeiten angezeigt werden |
| **Start-SQL** | SQL, das zu Beginn jeder Sitzung ausgeführt wird, zum Beispiel `SET ROLE reader` |

: Die Option „Schreibgeschützt“ verhindert versehentliche Änderungen. Wenn Sie Änderungen vollständig ausschließen möchten, melden Sie sich mit einem Datenbankbenutzer ohne Schreibrechte an. Das Start-SQL wird unverschlüsselt gespeichert. Geben Sie dort deshalb keine Passwörter ein.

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

## Datenbanken in AWS
where: + > In AWS-Konto suchen

Sie können Ihr AWS-Konto nach Datenbanken von RDS, Aurora, ElastiCache und DynamoDB durchsuchen und diese als Datenquellen hinzufügen.

1. Wählen Sie ein AWS-Profil und die Regionen aus, die durchsucht werden sollen.
2. Wählen Sie in der Liste die Datenbanken aus, die Sie hinzufügen möchten.

Passwörter und SSH-Server werden von AWS nicht bereitgestellt. Diese Angaben müssen Sie selbst eingeben.

## Ordner und Reihenfolge

Datenquellen lassen sich in Ordnern organisieren. Klicken Sie im Explorer auf die Schaltfläche **+**, um einen Ordner zu erstellen, und ziehen Sie die Datenquellen dann in den Ordner. Um die Reihenfolge zu ändern, ziehen Sie eine Datenquelle nach oben oder unten.

Sie können die Einstellungen einer Datenquelle auch an andere Personen weitergeben. Wählen Sie dazu die Datenquelle aus und drücken Sie {=secondary-c}. Wenn die andere Person den kopierten Text in ihren Explorer einfügt, wird dort die gleiche Datenquelle hinzugefügt. Das Passwort wird nicht mitkopiert.
