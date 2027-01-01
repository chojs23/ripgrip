# Dateien

## Dateien öffnen und speichern
menu: Datei > SQL-Datei öffnen
key: file.open file.save

Sie können SQL-Dateien öffnen und wie eine Konsole bearbeiten und ausführen. Alternativ können Sie eine Datei in das Fenster ziehen oder sie aus einem Terminal oder Dateimanager öffnen. Unten rechts im Editor wählen Sie die Datenquelle aus, auf der die Datei ausgeführt werden soll.

Wird die Datei von einem anderen Programm geändert, wird sie automatisch neu geladen. Haben Sie die Datei auch in ripgrip geändert, können Sie auswählen, welche Version Sie behalten möchten.

Die Kodierung und die Zeilenenden der Datei werden in der Statusleiste angezeigt. Klicken Sie darauf, um sie zu ändern.

## Ordner
menu: Datei > Ordner hinzufügen

Wenn Sie einen Ordner mit SQL-Dateien hinzufügen, wird er im Panel **Dateien** angezeigt. Dort können Sie Dateien erstellen, umbenennen und löschen.

Um die SQL-Dateien eines Ordners immer auf derselben Datenquelle auszuführen, klicken Sie mit der rechten Maustaste auf den Ordner und wählen Sie **Datenquelle**. Sie können die Datenquelle auch für einzelne Dateien festlegen.

## Datendateien abfragen
menu: Datei > Datendateien abfragen

Sie können Parquet-, CSV- und JSON-Dateien mit SQL abfragen, ohne sie in eine Datenbank zu importieren. Wählen Sie die Dateien aus, oder klicken Sie im Panel **Dateien** mit der rechten Maustaste auf eine Datei und wählen Sie **Mit SQL abfragen**. Parquet-Dateien können Sie auch in das Fenster ziehen.

![Eine Abfrage über eine Parquet-Datei](data-files)

Die Dateien werden mit [DuckDB](databases#duckdb) gelesen. Geben Sie in der Abfrage anstelle einer Tabelle den Pfad einer Datei ein. `*` steht für einen beliebigen Teil des Namens, zum Beispiel `'/data/sales-*.parquet'`.

## CSV-Dateien als Tabelle bearbeiten

Sie können eine CSV-Datei als Tabelle bearbeiten. Öffnen Sie die Datei und klicken Sie auf **Als Tabelle bearbeiten**. Nachdem Sie Zellen bearbeitet oder Zeilen hinzugefügt und gelöscht haben, speichern Sie die Datei mit {file.save}.

: Alle Zeilen müssen gleich viele Felder haben. Die Datei darf bis zu 100 MB groß sein.

## Frühere Versionen
menu: Bearbeiten > Frühere Versionen

Sie können frühere Versionen von Konsolen und Dateien wiederherstellen. Die Versionen werden 30 Tage lang aufbewahrt, wobei höchstens eine Version pro Minute gespeichert wird. Vergleichen Sie eine frühere Version mit dem aktuellen Text und stellen Sie einzelne Zeilen oder den ganzen Text wieder her.

Um eine gelöschte Datei wiederherzustellen, erstellen Sie eine leere Datei mit demselben Namen und öffnen Sie deren frühere Versionen.

## Befehlszeile

Sie können in einem Terminal Dateien öffnen, vergleichen und zusammenführen, SQL prüfen und formatieren und Datenquellen verwalten.

```
ripgrip report.sql --line 20
ripgrip diff old.sql new.sql
ripgrip merge ours.sql theirs.sql base.sql merged.sql
ripgrip inspect queries/
ripgrip format report.sql
ripgrip sources
```

Um alle Befehle und Optionen anzuzeigen, geben Sie `ripgrip --help` ein.

Unter macOS erstellen Sie zuerst einen Link zum Programm:

```
sudo ln -s /Applications/ripgrip.app/Contents/MacOS/ripgrip /usr/local/bin/ripgrip
```

Um ripgrip als Editor für Git zu verwenden, geben Sie den folgenden Befehl ein:

```
git config --global core.editor "ripgrip --wait"
```

Um Merge-Konflikte von Git in ripgrip zu lösen, geben Sie die folgenden Befehle ein. Verwenden Sie dann `git mergetool -t ripgrip`.

```
git config --global mergetool.ripgrip.cmd 'ripgrip merge "$LOCAL" "$REMOTE" "$BASE" "$MERGED"'
git config --global mergetool.ripgrip.trustExitCode true
```
