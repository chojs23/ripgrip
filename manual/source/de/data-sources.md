# Datenquellen

Eine Datenquelle ist eine gespeicherte Verbindung zu einer Datenbank.

![Das Fenster mit allen Datenquellen, Seite „Allgemein“](source-general)

## Datenquelle hinzufügen
menu: Datei > Datenquellen
key: sources

Klicken Sie auf **+** und wählen Sie den Datenbanktyp aus. Wenn Sie eine Verbindungs-URL haben, fügen Sie sie in das Feld **URL** ein, und ripgrip füllt die übrigen Felder aus. Das funktioniert auch mit JDBC-URLs und `mongodb+srv`-URLs.

ripgrip speichert Passwörter im Schlüsselbund des Systems. Unter Windows ist das die Anmeldeinformationsverwaltung, unter Linux GNOME Keyring oder KWallet. Wenn Sie **Passwörter im Schlüsselbund des Systems speichern** deaktivieren, fragt ripgrip das Passwort nach jedem Start ab.

Sie können jeder Datenquelle eine Farbe geben. Alles, was zu der Datenquelle gehört, trägt diese Farbe. Für Produktionsdatenbanken können Sie zum Beispiel Rot verwenden.

## SSH und TLS

Wenn die Datenbank nur über einen anderen Server erreichbar ist, geben Sie diesen unter **SSH-Server** ein. ripgrip verwendet dieselben Schlüssel, denselben Agenten und dieselbe `~/.ssh/config` wie der Befehl `ssh`. Der Server muss in der Liste der bekannten Hosts stehen. Ist das nicht der Fall, stellen Sie einmal im Terminal mit `ssh` eine Verbindung zu ihm her.

![Die Seite „SSH/TLS“](source-ssh)

Wenn Sie den SSH-Port oder den lokalen Port leer lassen, wählt ripgrip einen Port.

Unter **TLS** wählen Sie die Art der Verschlüsselung und ob ripgrip das Zertifikat des Servers prüft. Sie können auch ein CA-Zertifikat, ein Clientzertifikat und einen Clientschlüssel angeben. Schlüssel mit Passphrase unterstützt ripgrip nicht.

## Optionen

Die Optionen gelten für eine einzelne Datenquelle.

![Die Seite „Optionen“](source-options)

| Option | Beschreibung |
| --- | --- |
| **Schreibgeschützt** | Blockiert alle Anweisungen, die Daten oder die Struktur ändern |
| **Vor Änderungen fragen** | Zeigt jede Änderung an und führt sie erst nach Ihrer Bestätigung aus |
| **Transaktionen** | Legt fest, ob ripgrip jede Anweisung committet oder Sie selbst committen |
| **Zeitlimit für Verbindung** | Zeit, die ripgrip auf einen Server wartet, der nicht antwortet |
| **Zeitlimit** | Stoppt Abfragen, die länger dauern. Für Exporte und Importe gilt es nicht |
| **Verbindung halten** | Sendet in regelmäßigen Abständen eine Abfrage, damit Firewalls die Verbindung nicht trennen |
| **Automatisch trennen** | Trennt die Verbindung nach der eingestellten Zeit ohne Nutzung |
| **Zeitzone** | Zeitzone für die Anzeige von Zeiten |
| **Start-SQL** | SQL, das zu Beginn jeder Sitzung läuft, zum Beispiel `SET ROLE reader` |

: Der Schreibschutz verhindert versehentliche Änderungen. Um alle Änderungen zu blockieren, verwenden Sie einen Datenbankbenutzer ohne Schreibrechte. ripgrip speichert Start-SQL unverschlüsselt. Geben Sie dort keine Passwörter ein.

## Mehrere Datenbanken auf einem Server

Für einen Server mit PostgreSQL oder SQL Server brauchen Sie nur eine Datenquelle, auch wenn er mehrere Datenbanken enthält. Welche davon Sie sehen möchten, wählen Sie [im Explorer](explorer#choose-schemas) aus.

## Mehrere Datenquellen gemeinsam abfragen
where: + > Mehrere Datenquellen
for: SQL-Datenbanken, nur Lesezugriff

Eine verbundene Datenquelle liest aus anderen Datenquellen. So kann eine Abfrage Tabellen aus allen verwenden.

```sql
> SELECT c.name, l.level
> FROM shop.customers c
>   JOIN crm.levels l ON l.customer = c.id;|>
```

![Eine verbundene Datenquelle namens „all“ und eine Abfrage über zwei Datenbanken](joined)

Schreiben Sie den Namen der Datenquelle vor den Namen der Tabelle. Hat eine MySQL-Datenquelle keine festgelegte Datenbank, schreiben Sie `crm.db.table`.

: Bedingungen, die nur eine Tabelle betreffen, wertet der Server dieser Tabelle aus. ripgrip lädt aus jeder Tabelle höchstens 2.000.000 Zeilen und wandelt Dezimalzahlen in Gleitkommazahlen um.

## Datenbanken in AWS
where: + > In AWS-Konto suchen

Wählen Sie ein AWS-Profil und die Regionen für die Suche aus. ripgrip listet die gefundenen Datenbanken von RDS, Aurora, ElastiCache und DynamoDB auf und fügt die ausgewählten als Datenquellen hinzu. Passwörter und SSH-Server liefert AWS nicht. Diese geben Sie selbst ein.

## Ordner und Reihenfolge

Ordner erstellen Sie mit der Schaltfläche **+** im Explorer. Ziehen Sie eine Datenquelle in einen Ordner, oder ziehen Sie sie nach oben oder unten, um die Reihenfolge zu ändern.

Um eine Datenquelle weiterzugeben, wählen Sie sie aus und drücken Sie {=secondary-c}. Die andere Person kann den kopierten Text in ihren Explorer einfügen. Der Text enthält kein Passwort.
