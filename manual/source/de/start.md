# Erste Schritte
Vom leeren Fenster zum ersten Ergebnis.

## Installation

| System | Datei | |
| --- | --- | --- |
| macOS | `.dmg` | Öffnen und ripgrip in den Ordner „Programme“ ziehen |
| Windows | `setup.exe` | Ausführen |
| Linux | `.deb` oder `.AppImage` | Paket installieren oder das AppImage ausführbar machen und starten |

Mit [rustup](https://rustup.rs) können Sie ripgrip auch selbst bauen:

```
cargo run --release
```

## Mit einer Datenbank verbinden
menu: Datei > Datenquellen
key: sources

1. Klicken Sie auf **Neue Datenquelle**.
2. Wählen Sie den Datenbanktyp. Tragen Sie Host, Benutzer und Passwort ein, oder fügen Sie eine komplette URL ein.
3. Klicken Sie auf **Verbindung testen**. Danach steht dort die Version des Servers oder der Grund, warum es nicht geht.
4. Klicken Sie auf **OK**.

Für eine SQLite-Datei müssen Sie keine Datenquelle anlegen. Ziehen Sie die Datei ins Fenster, oder öffnen Sie sie mit ripgrip.

: SSH, TLS und alle anderen Optionen stehen unter [Datenquellen](data-sources).

## Eine Tabelle ansehen

Klappen Sie links im Explorer die Datenquelle auf und doppelklicken Sie auf eine Tabelle. Ein Klick auf einen Spaltennamen sortiert, ein Klick auf eine Zelle wählt sie aus. Mit einem Doppelklick ändern Sie die Zelle. Geschrieben wird erst, wenn Sie die Änderungen [übernehmen](editing#submit).

## Eine Abfrage ausführen
menu: Ausführen > Ausführen oder übernehmen
key: run

{console.new} öffnet eine Konsole. Schreiben Sie eine Abfrage und drücken Sie {run}.

```sql
> SELECT city, count(*)
> FROM customers
> GROUP BY city;|>

SELECT * FROM orders;
```

Der grüne Rahmen zeigt, was ausgeführt wird: die Anweisung am Cursor. Das Ergebnis erscheint darunter.

## Alles finden
key: go-to commands

{go-to} findet Tabellen, Spalten, Konsolen und Dateien, ein Teil des Namens genügt. {commands} findet Befehle und Einstellungen und zeigt ihre Tastenkürzel.
