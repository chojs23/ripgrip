# MCP-Server

Über den MCP-Server von ripgrip können KI-Tools wie Claude Code und Cursor auf Ihre Datenbanken zugreifen.

## Server einschalten
menu: Datei > MCP-Server

1. Aktivieren Sie **MCP-Server einschalten**.
2. Wählen Sie die Datenquellen aus, die die Tools verwenden dürfen. Die anderen Datenquellen sind für die Tools nicht sichtbar.
3. Klicken Sie neben Ihrem Tool auf **Automatisch einrichten** und starten Sie das Tool neu.

![Das Fenster des MCP-Servers mit einer ausgewählten Datenquelle](mcp)

**Automatisch einrichten** ist für Claude Code, Codex, Cursor und GitHub Copilot verfügbar. Bei anderen Tools klicken Sie auf **Konfiguration kopieren** und fügen Sie den Text in die Einstellungen des Tools ein.

Während Sie das Tool verwenden, muss ripgrip geöffnet sein.

## Verfügbare Funktionen

Die Tools können Datenquellen und Tabellen auflisten, die Struktur von Tabellen lesen, Abfragen ausführen und Ausführungspläne anzeigen. Eine Abfrage gibt höchstens 1.000 Zeilen zurück und wird nach 30 Sekunden gestoppt.

Passwörter werden nicht gesendet. Die Zeilen, die eine Abfrage zurückgibt, werden an den Anbieter des KI-Tools gesendet.

## Änderungen zulassen

Wählen Sie neben der Datenquelle **Lesen und schreiben** aus. ripgrip zeigt jede Anweisung an und führt sie erst nach Ihrer Bestätigung aus. Das Drücken von {=enter} gilt nicht als Bestätigung. Wenn Sie nicht innerhalb von 40 Sekunden antworten, wird die Anweisung abgelehnt.

: ripgrip prüft den Text der Anweisung und kann deshalb keine Änderungen erkennen, die eine Funktion vornimmt. Um alle Änderungen auszuschließen, verwenden Sie einen Datenbankbenutzer ohne Schreibrechte.
