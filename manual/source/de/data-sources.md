# Datenquellen

Eine Datenquelle ist eine gespeicherte Verbindung zu einer Datenbank.

![Das Fenster mit allen Datenquellen, Seite „Allgemein“](source-general)

## Datenquelle hinzufügen
menu: Datei > Datenquellen
key: sources

Klicken Sie auf **+** und wählen Sie den Datenbanktyp aus. Wenn Sie eine Verbindungs-URL haben, fügen Sie sie in das Feld **URL** ein. Die übrigen Felder werden dann automatisch ausgefüllt. JDBC-URLs und `mongodb+srv`-URLs werden ebenfalls unterstützt.

Passwörter werden im Schlüsselbund des Systems gespeichert. Unter macOS ist das der Schlüsselbund, unter Windows die Anmeldeinformationsverwaltung und unter Linux GNOME Keyring oder KWallet. Wenn Sie **Passwörter im Schlüsselbund des Systems speichern** deaktivieren, müssen Sie das Passwort nach jedem Start erneut eingeben.

Jeder Datenquelle können Sie eine Farbe zuweisen. Damit wird alles gekennzeichnet, was zu der Datenquelle gehört. Sie können beispielsweise Rot für Produktionsdatenbanken verwenden.

## SSH und TLS

Wenn die Datenbank nur über einen anderen Server erreichbar ist, geben Sie diesen unter **SSH-Server** ein. ripgrip verwendet dieselben Schlüssel, denselben Agenten und dieselbe `~/.ssh/config` wie der Befehl `ssh`. Der Server muss in der Liste der bekannten Hosts stehen. Ist das nicht der Fall, stellen Sie einmal im Terminal mit `ssh` eine Verbindung zu ihm her.

![Die Seite „SSH/TLS“](source-ssh)

Wenn Sie die Felder für den SSH-Port und den lokalen Port leer lassen, werden die Ports automatisch gewählt.

Unter **TLS** legen Sie fest, wie die Verbindung verschlüsselt und ob das Zertifikat des Servers geprüft wird. Außerdem können Sie ein CA-Zertifikat, ein Clientzertifikat und einen Clientschlüssel angeben. Schlüssel mit Passphrase werden nicht unterstützt.

## Optionen

Die Optionen gelten jeweils für eine einzelne Datenquelle.

![Die Seite „Optionen“](source-options)

| Option | Beschreibung |
| --- | --- |
| **Schreibgeschützt** | Blockiert alle Anweisungen, die Daten oder die Struktur ändern |
| **Vor Änderungen fragen** | Zeigt jede Änderung an und führt sie erst nach Ihrer Bestätigung aus |
| **Transaktionen** | Legt fest, ob Anweisungen automatisch oder manuell committet werden |
| **Zeitlimit für Verbindung** | Legt fest, wie lange auf einen Server gewartet wird, der nicht antwortet |
| **Zeitlimit** | Stoppt Abfragen, die länger dauern. Gilt nicht für Exporte und Importe |
| **Verbindung halten** | Sendet in regelmäßigen Abständen eine Abfrage, damit Firewalls die Verbindung nicht trennen |
| **Automatisch trennen** | Trennt die Verbindung, wenn sie für die eingestellte Zeit nicht verwendet wurde |
| **Zeitzone** | Legt fest, in welcher Zeitzone Zeiten angezeigt werden |
| **Start-SQL** | Wird zu Beginn jeder Sitzung ausgeführt, zum Beispiel `SET ROLE reader` |

: Der Schreibschutz verhindert versehentliche Änderungen. Um Änderungen vollständig auszuschließen, verwenden Sie einen Datenbankbenutzer ohne Schreibrechte. Start-SQL wird unverschlüsselt gespeichert. Geben Sie dort keine Passwörter ein.

## Mehrere Datenbanken auf einem Server

Wenn ein Server mit PostgreSQL oder SQL Server mehrere Datenbanken enthält, benötigen Sie dafür nur eine Datenquelle. Welche Datenbanken angezeigt werden, wählen Sie [im Explorer](explorer#choose-schemas) aus.

## Mehrere Datenquellen gemeinsam abfragen
where: + > Mehrere Datenquellen
for: SQL-Datenbanken, nur Lesezugriff

Eine verbundene Datenquelle liest aus anderen Datenquellen. In einer Abfrage können Sie dadurch Tabellen aus allen diesen Datenquellen verwenden.

```sql
> SELECT c.name, l.level
> FROM shop.customers c
>   JOIN crm.levels l ON l.customer = c.id;|>
```

![Eine verbundene Datenquelle namens „all“ und eine Abfrage über zwei Datenbanken](joined)

Geben Sie vor dem Namen der Tabelle den Namen der Datenquelle an. Wenn für eine MySQL-Datenquelle keine Datenbank festgelegt ist, schreiben Sie `crm.db.table`.

: Bedingungen, die sich nur auf eine Tabelle beziehen, werden auf deren Server ausgewertet. Aus jeder Tabelle werden höchstens 2.000.000 Zeilen geladen. Dezimalzahlen werden in Gleitkommazahlen umgewandelt.

## Datenbanken in AWS
where: + > In AWS-Konto suchen

Wählen Sie ein AWS-Profil und die Regionen aus, die durchsucht werden sollen. ripgrip listet die gefundenen Datenbanken von RDS, Aurora, ElastiCache und DynamoDB auf und fügt die ausgewählten als Datenquellen hinzu. Passwörter und SSH-Server stellt AWS nicht bereit. Geben Sie diese selbst ein.

## Ordner und Reihenfolge

Mit der Schaltfläche **+** im Explorer können Sie auch Ordner erstellen. Ziehen Sie eine Datenquelle in einen Ordner, oder ziehen Sie sie nach oben oder unten, um die Reihenfolge zu ändern.

Um eine Datenquelle weiterzugeben, wählen Sie sie aus und drücken Sie {=secondary-c}. Die andere Person kann den kopierten Text in ihren Explorer einfügen. Das Passwort ist in dem Text nicht enthalten.
