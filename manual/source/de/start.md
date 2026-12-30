# Erste Schritte

## Installation

| System | Datei | |
| --- | --- | --- |
| macOS | `.dmg` | Öffnen Sie die Datei und ziehen Sie ripgrip in den Ordner „Programme“ |
| Windows | `setup.exe` | Führen Sie das Installationsprogramm aus |
| Linux | `.deb` oder `.AppImage` | Installieren Sie das Paket, oder machen Sie das AppImage ausführbar und starten Sie es |

Wenn Sie ripgrip selbst kompilieren möchten, installieren Sie [rustup](https://rustup.rs) und führen Sie im Quellcodeordner folgenden Befehl aus:

```
cargo run --release
```

## Verbindung zu einer Datenbank herstellen
menu: Datei > Datenquellen
key: sources

1. Klicken Sie auf **Neue Datenquelle**.
2. Wählen Sie den Datenbanktyp aus und geben Sie Host, Benutzer und Passwort ein. Sie können auch eine Verbindungs-URL einfügen.
3. Klicken Sie auf **Verbindung testen**. ripgrip zeigt die Version des Servers an oder, wenn die Verbindung fehlschlägt, den Fehler.
4. Klicken Sie auf **OK**.

Für SQLite-Dateien müssen Sie vorher keine Datenquelle hinzufügen. Ziehen Sie die Datei in das Fenster oder öffnen Sie sie mit ripgrip.

: Informationen zu SSH, TLS und den weiteren Optionen finden Sie unter [Datenquellen](data-sources).

## Tabelle öffnen

Klappen Sie im Explorer die Datenquelle aus und doppelklicken Sie auf eine Tabelle. Ein Klick auf einen Spaltennamen sortiert die Zeilen nach dieser Spalte.

Zum Bearbeiten doppelklicken Sie auf eine Zelle. ripgrip speichert Änderungen in der Datenbank, wenn Sie sie [übernehmen](editing#submit).

## Abfrage ausführen
menu: Ausführen > Ausführen oder übernehmen
key: run

Öffnen Sie mit {console.new} eine Konsole, geben Sie eine Abfrage ein und drücken Sie {run}. ripgrip führt die Anweisung am Cursor aus und öffnet das Ergebnis unter der Konsole.

![Eine Konsole mit einer Abfrage und dem Ergebnis](overview)

## Tabellen und Befehle suchen
key: go-to commands

Um eine Tabelle, Spalte, Konsole oder Datei zu suchen, drücken Sie {go-to} und geben Sie einen Teil des Namens ein. Befehle und Einstellungen finden Sie mit {commands}.
