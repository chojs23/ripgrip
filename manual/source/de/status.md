# Serverstatus
Was der Server gerade tut, wer verbunden ist und wer auf wen wartet.

## Übersicht
where: Rechtsklick auf eine Datenquelle > Status anzeigen

Die Zahlen und die Liste darunter werden alle 5 Sekunden neu geladen. Der Knopf mit der Uhr schaltet das ab.

![Der Status eines PostgreSQL-Servers](status)

| Datenbank | Was Sie sehen |
| --- | --- |
| PostgreSQL, MySQL und Verwandte, SQL Server | Sitzungen, Sperren, aufwendigste Anweisungen |
| Redis | Speicher, Clients, langsame Befehle |
| MongoDB | Laufende Operationen |
| SQLite | Größe und Einstellungen der Datei |
| DynamoDB | Tabellen, Indizes und ihre Kapazität |

## Eine Abfrage stoppen

Wählen Sie eine Sitzung aus. Der erste Knopf rechts stoppt ihre Abfrage, der zweite schließt die ganze Verbindung. ripgrip zeigt, wem die Sitzung gehört, und fragt vorher.

: Nicht bei schreibgeschützten Datenquellen. Bei SQL Server lässt sich nur die Verbindung schließen.

## Sperren

Jede Zeile ist eine Sitzung, die wartet oder auf die andere warten. Im Bild wartet die zweite Sitzung auf die erste und die dritte auf die zweite. Zu prüfen ist also die erste.

![Wer auf wen wartet](locks)
