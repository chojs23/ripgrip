# Redis

## Schlüssel anzeigen

Doppelklicken Sie im Explorer auf eine Datenbank, um ihre Schlüssel anzuzeigen. ripgrip gruppiert die Schlüssel nach den Doppelpunkten in ihren Namen, sodass `user:ada` im Ordner `user` liegt. Sie können die Schlüssel mit einem Muster wie `user:*` und nach dem Typ filtern.

![Schlüssel, die mit „user“ beginnen, und die Felder eines Schlüssels](redis)

ripgrip liest die Schlüssel mit `SCAN` in kleinen Schritten und blockiert den Server nicht.

## Schlüssel bearbeiten

Mit den Schaltflächen über der Liste können Sie einen Schlüssel erstellen, seine Ablaufzeit ändern oder ihn löschen. Um einen Schlüssel umzubenennen oder zu duplizieren, klicken Sie mit der rechten Maustaste darauf. Die Ablaufzeit geben Sie im Format `90s`, `15m`, `2h` oder `7d` ein.

Die Felder eines Hashs, die Member eines Sets und die Einträge einer Liste können Sie [wie die Zeilen einer Tabelle](editing) bearbeiten.

: Strings über 1 MiB können Sie nicht bearbeiten. Die Einträge eines Streams können Sie hinzufügen und löschen, aber nicht ändern.

## Streams und Kanäle

Zu einem Stream zeigt ripgrip auch die Consumer-Gruppen an. Sie können Gruppen erstellen und ihre Position ändern. Ausstehende Einträge können Sie bestätigen oder an einen anderen Consumer übergeben.

Um Kanäle zu abonnieren und Nachrichten zu senden, klicken Sie mit der rechten Maustaste auf die Datenquelle und wählen Sie **Kanäle anzeigen**.

## Speicheranalyse
where: Rechtsklick auf eine Datenbank > Speicher analysieren

Die Analyse listet die größten Schlüssel auf und zeigt den belegten Speicher nach Namensmuster, Typ und Ablaufzeit an. Im Bild belegt der Schlüssel `jobs` 70 % des Speichers.

![Der belegte Speicher nach Namensmuster](redis-memory)

: Das Ergebnis ist eine Schätzung aus bis zu 100.000 Schlüsseln. Klicken Sie auf **Alle Schlüssel lesen**, um die übrigen einzubeziehen.
