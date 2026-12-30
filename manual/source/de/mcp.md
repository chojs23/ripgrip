# MCP-Server

Über den MCP-Server können KI-Tools wie Claude Code und Cursor die Datenbanken abfragen, die Sie in ripgrip hinzugefügt haben. Standardmäßig ist der MCP-Server ausgeschaltet.

## Server einschalten
menu: Datei > MCP-Server

1. Aktivieren Sie **MCP-Server einschalten**.
2. Wählen Sie die Datenquellen aus, die KI-Tools verwenden dürfen. Die anderen Datenquellen sind für die Tools nicht sichtbar.
3. Klicken Sie neben Ihrem KI-Tool auf **Automatisch einrichten**.
4. Starten Sie das KI-Tool neu.

![Das Fenster des MCP-Servers mit einer ausgewählten Datenquelle](mcp)

**Automatisch einrichten** ist für Claude Code, Codex, Cursor und GitHub Copilot verfügbar. Um ein anderes Tool zu verbinden, klicken Sie auf **Konfiguration kopieren** und fügen Sie den kopierten Text in die Einstellungen des Tools ein.

ripgrip muss geöffnet sein, während Sie das KI-Tool verwenden.

## Verfügbare Funktionen

KI-Tools können die folgenden Aktionen ausführen:

- Datenquellen und Tabellen auflisten
- Struktur von Tabellen anzeigen
- Abfragen ausführen
- Ausführungspläne anzeigen

Pro Abfrage werden bis zu 1.000 Zeilen zurückgegeben. Abfragen, die länger als 30 Sekunden dauern, werden gestoppt.

Passwörter werden nicht an KI-Tools weitergegeben. Die Daten, die eine Abfrage zurückgibt, werden an den Anbieter des KI-Tools gesendet.

## Änderungen zulassen

Standardmäßig können KI-Tools Daten nur lesen. Um auch Änderungen zuzulassen, wählen Sie neben der Datenquelle **Lesen und schreiben** aus.

Wenn ein KI-Tool versucht, Daten zu ändern, wird die Anweisung in einem Bestätigungsfenster angezeigt und erst nach Ihrer Bestätigung ausgeführt. Durch Drücken von {=enter} wird sie nicht ausgeführt. Wenn Sie nicht innerhalb von 40 Sekunden reagieren, wird die Anfrage abgelehnt.

: Geprüft wird nur der Text einer Anweisung. Änderungen, die innerhalb einer Funktion vorgenommen werden, können daher nicht erkannt werden. Wenn Sie Änderungen vollständig ausschließen möchten, melden Sie sich mit einem Datenbankbenutzer ohne Schreibrechte an.
