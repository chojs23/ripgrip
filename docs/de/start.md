# Erste Schritte

## Installation

| System | Download | |
| --- | --- | --- |
| macOS | [Apple-Chip](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-macos-arm64.dmg), [Intel](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-macos-x86_64.dmg) | Öffnen Sie die Datei und ziehen Sie ripgrip in den Ordner „Programme“ |
| Windows | [.exe](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-windows-x64-setup.exe), [.zip](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-windows-x64.zip) | Führen Sie das Installationsprogramm aus, oder entpacken Sie die .zip-Datei und starten Sie `ripgrip.exe` |
| Linux | [.deb](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-linux-x86_64.deb), [.AppImage](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-linux-x86_64.AppImage) | Installieren Sie das Paket oder machen Sie das AppImage ausführbar und starten Sie es |

Unter macOS können Sie ripgrip auch mit [Homebrew](https://brew.sh) installieren:

```
brew install --cask chojs23/tap/ripgrip
```

ripgrip ist nicht von Apple notarisiert. Homebrew entfernt das Quarantäne-Attribut der App, sodass die folgende Sicherheitswarnung nicht angezeigt wird.

Beim ersten Start zeigen macOS und Windows eine Sicherheitswarnung an. So öffnen Sie ripgrip:

- macOS: Klicken Sie unter Systemeinstellungen > Datenschutz & Sicherheit auf „Dennoch öffnen“.
- Windows: Klicken Sie auf „Weitere Informationen“ und dann auf „Trotzdem ausführen“.

Wenn Sie ripgrip aus dem Quellcode erstellen möchten, installieren Sie [rustup](https://rustup.rs) und führen Sie im Quellcodeordner den folgenden Befehl aus:

```
cargo run --release
```

## Verbindung zu einer Datenbank herstellen
menu: Datei > Datenquellen
key: sources

Um eine Verbindung zu einer Datenbank herzustellen, legen Sie die Verbindungsdaten als Datenquelle an.

1. Klicken Sie auf **Neue Datenquelle**.
2. Wählen Sie den Datenbanktyp aus.
3. Geben Sie Host, Benutzer und Passwort ein. Wenn Sie eine Verbindungs-URL haben, können Sie diese stattdessen in das Feld **URL** einfügen.
4. Klicken Sie auf **Verbindung testen**.
5. Klicken Sie auf **OK**.

SQLite- und DuckDB-Dateien können Sie auch ohne Datenquelle öffnen. Ziehen Sie die Datei dazu in das Fenster oder öffnen Sie sie mit ripgrip.

: Informationen zu SSH, TLS und weiteren Verbindungsoptionen finden Sie unter [Datenquellen](data-sources).

## Tabelle öffnen

Klappen Sie die Datenquelle im Explorer auf und doppelklicken Sie auf eine Tabelle, um deren Daten anzuzeigen.

- Um die Daten zu sortieren, klicken Sie auf einen Spaltennamen.
- Um einen Wert zu bearbeiten, doppelklicken Sie auf die Zelle. Ihre Änderungen werden erst in der Datenbank gespeichert, wenn Sie sie [übernehmen](editing#submit).

## Abfrage ausführen
menu: Ausführen > Ausführen oder übernehmen
key: run

1. Drücken Sie {console.new}, um eine Konsole zu öffnen.
2. Geben Sie eine Abfrage ein.
3. Drücken Sie {run}.

Die Abfrage am Cursor wird ausgeführt und das Ergebnis unter der Konsole angezeigt.

![Eine Konsole mit einer Abfrage und dem Ergebnis](overview)

## Tabellen und Befehle suchen
key: go-to commands

Wenn Sie eine Tabelle, Spalte, Konsole oder Datei suchen, drücken Sie {go-to} und geben Sie einen Teil des Namens ein. Befehle und Einstellungen finden Sie mit {commands}.
