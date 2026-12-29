# Redis
Schlüssel als Baum, die Werte daneben.

## Schlüssel durchsuchen

Doppelklicken Sie im Explorer auf eine Datenbank. Die Ordner ergeben sich aus den Doppelpunkten in den Namen, `user:ada` liegt also in `user`. Oben filtern Sie nach einem Muster wie `user:*` und daneben nach dem Typ.

![Schlüssel, die mit user beginnen, und die Felder eines davon](redis)

ripgrip liest die Namen in kleinen Schritten mit `SCAN` und blockiert den Server dabei nicht.

## Schlüssel ändern

Mit den Knöpfen über der Liste legen Sie einen Schlüssel an, ändern die Ablaufzeit oder löschen Schlüssel. Umbenennen und Kopieren finden Sie im Kontextmenü. Eine Ablaufzeit schreiben Sie als `90s`, `15m`, `2h` oder `7d`.

Werte bearbeiten Sie [wie Zeilen](editing): die Felder eines Hashs, die Member eines Sets, die Einträge einer Liste.

: Texte über 1 MiB lassen sich nicht bearbeiten. Einträge eines Streams lassen sich hinzufügen und löschen, aber nicht ändern.

## Streams und Kanäle

Zu einem Stream gibt es eine Liste seiner Consumer-Gruppen. Sie können Gruppen anlegen und verschieben und ausstehende Einträge bestätigen oder an einen anderen Consumer übergeben.

**Kanäle anzeigen** im Menü der Datenquelle abonniert Kanäle und sendet Nachrichten.

## Was den Speicher belegt
where: Rechtsklick auf eine Datenbank > Speicher analysieren

Die größten Schlüssel und der Speicher nach Namensmuster, Typ und Ablaufzeit. Im Bild belegt ein einziger Schlüssel namens `jobs` 70 Prozent.

![Der Speicher nach Namensmuster](redis-memory)

: Gemessen werden die ersten 100.000 Schlüssel, das ist eine brauchbare Stichprobe. **Alle Schlüssel lesen** misst auch den Rest.
