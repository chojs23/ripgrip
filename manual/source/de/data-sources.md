# Datenquellen
Eine Datenquelle ist eine gespeicherte Verbindung: wo die Datenbank liegt, wer Sie sind und wie vorsichtig ripgrip mit ihr umgehen soll.

![Das Fenster mit allen Datenquellen, Seite „Allgemein“](source-general)

## Datenquelle anlegen
menu: Datei > Datenquellen
key: sources

Klicken Sie auf **+** und wählen Sie den Datenbanktyp. Wenn Sie eine URL haben, fügen Sie sie bei **URL** ein, die übrigen Felder füllen sich dann von selbst. JDBC-URLs und `mongodb+srv` gehen auch.

Passwörter liegen im Schlüsselbund des Systems: unter macOS im Schlüsselbund, unter Windows in der Anmeldeinformationsverwaltung, unter Linux in GNOME Keyring oder KWallet. Ohne das Häkchen bei **Passwörter im Schlüsselbund des Systems speichern** fragt ripgrip nach jedem Start neu.

Die Farbe markiert alles, was zu dieser Datenquelle gehört. Rot für die Produktion hat sich bewährt.

## SSH und TLS

Füllen Sie **SSH-Server** aus, wenn die Datenbank nur über einen anderen Rechner erreichbar ist. ripgrip nimmt dieselben Schlüssel, denselben Agent und dieselben Einstellungen wie Ihr `ssh`-Befehl, auch `~/.ssh/config`. Der Server muss schon als Host bekannt sein. Verbinden Sie sich also einmal im Terminal mit `ssh`.

![Die Seite „SSH/TLS“](source-ssh)

SSH-Port und lokaler Port werden automatisch gewählt, wenn die Felder leer bleiben.

**TLS** legt fest, wie die Verbindung verschlüsselt und ob das Zertifikat geprüft wird. Ein eigenes CA-Zertifikat, ein Client-Zertifikat und dessen Schlüssel lassen sich angeben. Schlüssel mit Passphrase funktionieren hier nicht.

## Optionen

Sie gelten für eine einzelne Datenquelle. Alle können so bleiben, wie sie sind.

![Die Seite „Optionen“](source-options)

| Option | Wirkung |
| --- | --- |
| **Schreibgeschützt** | Lehnt alles ab, was Daten oder Struktur ändert |
| **Vor Änderungen fragen** | Zeigt jede Änderung und wartet auf Ihre Antwort |
| **Transaktionen** | Committet jede Anweisung einzeln oder wartet auf Sie |
| **Zeitlimit für Verbindung** | Wie lange ripgrip auf einen Server wartet, der nicht antwortet |
| **Zeitlimit** | Stoppt Abfragen, die länger dauern. Für Export und Import gilt es nicht |
| **Verbindung halten** | Schickt ab und zu eine kleine Abfrage, damit keine Firewall die Verbindung kappt |
| **Automatisch trennen** | Schließt Verbindungen, die Sie nicht mehr benutzen |
| **Zeitzone** | Zeigt Zeiten in einer anderen Zone als der des Servers |
| **Start-SQL** | Läuft zu Beginn jeder Sitzung, zum Beispiel `SET ROLE reader` |

: Der Schreibschutz bewahrt vor Versehen. Gegen Absicht hilft nur ein Datenbankbenutzer ohne Schreibrechte. Start-SQL wird im Klartext gespeichert, schreiben Sie also kein Passwort hinein.

## Mehrere Datenbanken auf einem Server

Bei PostgreSQL, SQL Server und einigen anderen liegen viele Datenbanken auf einem Server. Lassen Sie **Datenbank**, wie es ist, und wählen Sie im Explorer, [welche Sie sehen wollen](explorer#choose-schemas).

## Mehrere Datenquellen in einer Abfrage
where: + > Mehrere Datenquellen
for: SQL-Datenbanken, nur zum Lesen

Eine verbundene Datenquelle hat keinen eigenen Server. Mit ihr liest eine Abfrage aus mehreren anderen:

```sql
> SELECT c.name, l.level
> FROM shop.customers c
>   JOIN crm.levels l ON l.customer = c.id;|>
```

![Eine verbundene Datenquelle namens „all“ und eine Abfrage über zwei Datenbanken](joined)

Vorn steht der Name der Datenquelle, dann die Tabelle. Hat eine MySQL-Quelle keine Datenbank, schreiben Sie `crm.db.table`.

: Bedingungen, die nur eine Tabelle betreffen, prüft deren eigener Server. Je Tabelle werden höchstens 2.000.000 Zeilen geholt. Aus Dezimalzahlen werden dabei Gleitkommazahlen.

## Datenbanken in AWS
where: + > In AWS-Konto suchen

Wählen Sie ein Profil aus Ihrer AWS-Konfiguration und die Regionen. ripgrip listet die Datenbanken von RDS, Aurora, ElastiCache und DynamoDB auf und legt die angekreuzten als Datenquellen an. Passwörter und SSH-Server verrät AWS nicht, die tragen Sie selbst ein.

## Ordner und Reihenfolge

Das **+** im Explorer legt auch Ordner an. Ziehen Sie Datenquellen hinein oder nach oben und unten. Um eine Datenquelle weiterzugeben, kopieren Sie sie mit {=secondary-c}. Die andere Person fügt den Text in ihren Explorer ein. Das Passwort ist nicht dabei.
