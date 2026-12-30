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

Die Tools können Datenquellen und Tabellen auflisten, die Struktur von Tabellen lesen, Abfragen ausführen und Ausführungspläne anzeigen. Eine Abfrage gibt höchstens 1.000 Zeilen zurück. ripgrip stoppt Abfragen, die länger als 30 Sekunden dauern.

ripgrip sendet keine Passwörter. Das KI-Tool sendet die Zeilen einer Abfrage an seinen Anbieter.

## Änderungen zulassen

Wählen Sie neben der Datenquelle **Lesen und schreiben** aus. ripgrip zeigt jede Anweisung an und führt sie erst nach Ihrer Bestätigung aus. {=enter} gilt nicht als Bestätigung. Wenn Sie nicht innerhalb von 40 Sekunden antworten, lehnt ripgrip die Anweisung ab.

: ripgrip prüft den Text der Anweisung und kann deshalb keine Änderungen erkennen, die eine Funktion vornimmt. Um alle Änderungen zu blockieren, verwenden Sie einen Datenbankbenutzer ohne Schreibrechte.
