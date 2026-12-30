# Redis

## Schlüssel anzeigen

Doppelklicken Sie im Explorer auf eine Datenbank, um ihre Schlüssel anzuzeigen. Die Schlüssel werden anhand der Doppelpunkte in ihren Namen gruppiert, sodass `user:ada` im Ordner `user` liegt. Sie können die Schlüssel mit einem Muster wie `user:*` und nach dem Typ filtern.

![Schlüssel, die mit „user“ beginnen, und die Felder eines Schlüssels](redis)

ripgrip liest die Schlüssel mit `SCAN` in kleinen Schritten, sodass der Server nicht blockiert wird.

## Schlüssel bearbeiten

Mit den Schaltflächen über der Liste können Sie einen Schlüssel erstellen, seine Ablaufzeit ändern oder ihn löschen. Um einen Schlüssel umzubenennen oder zu duplizieren, klicken Sie mit der rechten Maustaste darauf. Die Ablaufzeit geben Sie im Format `90s`, `15m`, `2h` oder `7d` ein.

Die Felder eines Hashs, die Member eines Sets und die Einträge einer Liste können Sie [wie die Zeilen einer Tabelle](editing) bearbeiten.

: Strings, die größer als 1 MiB sind, können nicht bearbeitet werden. Einträge eines Streams können hinzugefügt und gelöscht, aber nicht geändert werden.

## Streams und Kanäle

Zu einem Stream zeigt ripgrip auch die Consumer-Gruppen an. Sie können Gruppen erstellen und ihre Position ändern. Ausstehende Einträge können Sie bestätigen oder an einen anderen Consumer übergeben.

Um Kanäle zu abonnieren und Nachrichten zu senden, klicken Sie mit der rechten Maustaste auf die Datenquelle und wählen Sie **Kanäle anzeigen**.

## Speicheranalyse
where: Rechtsklick auf eine Datenbank > Speicher analysieren

Die Analyse listet die größten Schlüssel auf und zeigt den belegten Speicher nach Namensmuster, Typ und Ablaufzeit an. Im Bild belegt der Schlüssel `jobs` 70 % des Speichers.

![Der belegte Speicher nach Namensmuster](redis-memory)

: Das Ergebnis ist eine Schätzung auf der Grundlage von bis zu 100.000 Schlüsseln. Um auch die übrigen Schlüssel einzubeziehen, klicken Sie auf **Alle Schlüssel lesen**.
