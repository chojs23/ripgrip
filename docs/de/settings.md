# Einstellungen

![Die Seite „Darstellung“](settings)

## Einstellung suchen
menu: ripgrip > Einstellungen
key: settings

Um eine Einstellung zu finden, geben Sie im Suchfeld ein Wort wie „dunkel“ oder „Schrift“ ein.

## Darstellung

Sie können die Sprache, den Zoom, das Design und die Schriften ändern.

ripgrip ist auf Englisch, Deutsch, Spanisch, Französisch, Koreanisch, Japanisch und Chinesisch verfügbar. Standardmäßig wird die Sprache des Betriebssystems verwendet.

## Designs #themes

Sie können ein helles und ein dunkles Design auswählen. Unter **Modus** legen Sie fest, welches davon verwendet wird. Um der Einstellung des Betriebssystems zu folgen, wählen Sie **Wie das System**.

So erstellen Sie ein eigenes Design:

1. Wählen Sie im Menü eines Designs **Farben bearbeiten**.
2. Klicken Sie auf eine Farbe und wählen Sie eine neue aus. Bei einem mitgelieferten Design werden die Änderungen in einer Kopie gespeichert.

Um ein Design weiterzugeben, wählen Sie in seinem Menü **Exportieren…**. Um ein Design aus einer Datei hinzuzufügen, klicken Sie auf **Importieren…**.

Eine Designdatei ist eine JSON-Datei. Für Farben, die in der Datei fehlen, werden die Farben von ripgrip Light oder ripgrip Dark verwendet.

```json
{
  "name": "Night",
  "mode": "dark",
  "colors": {
    "surface": "#101820",
    "keyword": "#ffb454"
  }
}
```

## Tastenkürzel

Um ein Tastenkürzel zu ändern, klicken Sie darauf und drücken Sie die neuen Tasten. Einem Befehl können Sie mehrere Tastenkürzel zuweisen.

![Die Seite „Tastenkürzel“](settings-shortcuts)

Wenn Sie die Tastenkürzel von DataGrip oder VS Code verwenden möchten, wählen Sie diese oben auf der Seite aus.

## Datumsangaben und Zahlen

Auf der Seite **Daten** können Sie festlegen, wie Datumsangaben, Zahlen und NULL angezeigt werden. Beim Bearbeiten und Kopieren von Daten werden die ursprünglichen Werte verwendet.

## Proxy

Auf der Seite **Netzwerk** können Sie einen SOCKS5- oder HTTP-Proxy einrichten. Der Proxy wird für alle Verbindungen außer `localhost` verwendet. Für Verbindungen über SSH gelten die Einstellungen in `~/.ssh/config`.

## Updates #updates
menu: ripgrip > Nach Updates suchen

Auf der Seite **Version und Updates** sehen Sie die Version von ripgrip und können eine neue installieren. ripgrip sucht einmal am Tag nach neuen Versionen.

Um neue Versionen automatisch zu installieren, wählen Sie unter **Neue Versionen** die Option **Automatisch installieren**. Das Update wird beim Beenden von ripgrip installiert.

Wenn Sie ripgrip mit einem `.deb`-Paket installiert haben, laden Sie die neue Version von der [Download-Seite](start#install) herunter.

## Einstellungen exportieren
menu: Datei > Einstellungen exportieren

Sie können Ihre Einstellungen in einer Datei speichern und auf einem anderen Computer importieren. Die Datei enthält die Einstellungen, Vorlagen, Datenquellen und Konsolen. Passwörter sind nicht enthalten.

## Diagnosebericht
menu: Hilfe > Diagnosebericht speichern

Sie können Informationen, die bei der Suche nach der Ursache eines Problems helfen, in einer Datei speichern. Der Bericht enthält die Versionen von ripgrip und des Betriebssystems sowie die letzten Meldungen. SQL und Datenwerte sind nicht enthalten.
