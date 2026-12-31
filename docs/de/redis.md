# Redis

## Schlüssel anzeigen

Doppelklicken Sie im Explorer auf eine Datenbank, um ihre Schlüssel anzuzeigen. Die Schlüssel werden anhand der Doppelpunkte in ihren Namen in Ordnern gruppiert. So wird `user:ada` zum Beispiel im Ordner `user` angezeigt. Sie können die Schlüssel nach Typ und mit einem Muster wie `user:*` filtern.

![Schlüssel, die mit „user“ beginnen, und die Felder eines Schlüssels](redis)

Die Schlüssel werden mit dem Befehl `SCAN` gelesen.

## Schlüssel bearbeiten

Mit den Schaltflächen unter der Liste können Sie Schlüssel hinzufügen und löschen sowie ihre Ablaufzeit ändern. Geben Sie die Ablaufzeit im Format `90s`, `15m`, `2h` oder `7d` ein. Um einen Schlüssel umzubenennen oder zu kopieren, klicken Sie mit der rechten Maustaste darauf.

Die Felder eines Hashs, die Member eines Sets und die Einträge einer Liste können Sie auf die gleiche Weise bearbeiten wie die [Zeilen einer Tabelle](editing).

: Strings, die größer als 1 MiB sind, können nicht bearbeitet werden. Stream-Einträge können hinzugefügt und gelöscht, aber nicht geändert werden.

## Redis Cluster

Um eine Verbindung zu einem Redis Cluster herzustellen, geben Sie die Adresse eines seiner Server ein. Die anderen Server werden automatisch gefunden.

: Befehle mit mehreren Schlüsseln wie `DEL` und `MSET` werden aufgeteilt, wenn die Schlüssel auf verschiedenen Servern liegen. Sie sind dann nicht atomar.

## Streams und Kanäle

Wenn Sie einen Stream öffnen, werden auch seine Consumer-Gruppen angezeigt. Sie können Consumer-Gruppen erstellen und ihre Position ändern. Ausstehende Einträge können bestätigt oder an einen anderen Consumer übergeben werden.

Um Kanäle zu abonnieren oder Nachrichten zu senden, klicken Sie mit der rechten Maustaste auf die Datenquelle und wählen Sie **Kanäle anzeigen** aus.

## Speicheranalyse
where: Rechtsklick auf eine Datenbank > Speicher analysieren

Mit der Speicheranalyse finden Sie heraus, welche Schlüssel den meisten Speicher belegen. Aufgelistet werden die größten Schlüssel sowie der belegte Speicher nach Namensmuster, Typ und Ablaufzeit.

![Der belegte Speicher nach Namensmuster](redis-memory)

: Das Ergebnis ist eine Schätzung auf der Grundlage von bis zu 100.000 Schlüsseln. Um auch die übrigen Schlüssel einzubeziehen, klicken Sie auf **Alle Schlüssel lesen**.
