# MCP-Server
Lässt KI-Werkzeuge wie Claude Code oder Cursor über ripgrip auf Ihre Datenbanken zugreifen.

## Einschalten
menu: Datei > MCP-Server

1. Kreuzen Sie **MCP-Server einschalten** an.
2. Kreuzen Sie die Datenquellen an, die das Werkzeug benutzen darf. Alle anderen sieht es nicht.
3. Klicken Sie neben Ihrem Werkzeug auf **Automatisch einrichten** und starten Sie es neu.

![Das Fenster des MCP-Servers, eine Datenquelle ist angekreuzt](mcp)

ripgrip kennt Claude Code, Codex, Cursor und GitHub Copilot. Für andere kopiert **Konfiguration kopieren** die nötigen Einstellungen.

Solange das Werkzeug damit arbeitet, muss ripgrip laufen.

## Was ein Werkzeug kann

Es kann Datenquellen und Tabellen auflisten, ihre Struktur lesen, Abfragen ausführen und Pläne abrufen. Eine Abfrage liefert höchstens 1.000 Zeilen und wird nach 30 Sekunden gestoppt.

Ihre Passwörter werden nie übertragen. Was eine Abfrage liest, geht an den Dienst hinter dem Werkzeug. Überlegen Sie sich das bei Kundendaten gut.

## Schreiben erlauben

Wählen Sie neben einer Datenquelle **Lesen und schreiben**. ripgrip zeigt Ihnen dann jede Anweisung, bevor sie läuft, und wartet. {=enter} bestätigt sie nicht. Antworten Sie nicht innerhalb von 40 Sekunden, wird sie abgelehnt.

: Geprüft wird der Text einer Anweisung. Was eine Funktion im Inneren tut, ist daran nicht zu erkennen. Am sichersten ist ein Datenbankbenutzer ohne Schreibrechte.
