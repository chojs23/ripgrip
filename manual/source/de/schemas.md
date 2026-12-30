# Tabellen und Schemas

## Tabelle ändern
where: Rechtsklick auf eine Tabelle > Tabelle ändern
key: explorer.modify

Sie können die Struktur einer Tabelle ändern, ohne SQL zu schreiben. Nehmen Sie die Änderungen auf den Tabs für Spalten, Indizes und Fremdschlüssel vor. Unten sehen Sie das SQL, das ausgeführt wird.

![Eine neue Spalte und die Anweisung, die sie hinzufügt](modify-table)

Um eine Tabelle zu erstellen, klicken Sie mit der rechten Maustaste auf ein Schema und wählen Sie **Neue Tabelle…** aus. Es wird das gleiche Fenster geöffnet wie beim Ändern einer Tabelle.

In SQLite lassen sich einige Teile einer vorhandenen Tabelle nicht direkt ändern. In diesem Fall erstellt ripgrip eine neue Tabelle mit den Änderungen, kopiert die Daten und ersetzt die alte Tabelle durch die neue.

## Objekte umbenennen, leeren und löschen
key: explorer.rename explorer.drop

Wenn Sie ein Objekt umbenennen, leeren oder löschen, wird zuerst ein Bestätigungsfenster mit dem SQL angezeigt.

Sie können auch mehrere Objekte auswählen und gemeinsam löschen. Die Objekte werden in der Reihenfolge gelöscht, die aufgrund der Fremdschlüssel erforderlich ist.

## Views und Routinen

Views und Routinen schreiben Sie als SQL in einer Konsole. Klicken Sie im Explorer mit der rechten Maustaste darauf, um die folgenden Befehle zu verwenden:

- **Neue View in Konsole** fügt eine Anweisung zum Erstellen einer View in eine Konsole ein.
- **In Konsole aufrufen** fügt eine Anweisung zum Aufrufen der Routine in eine Konsole ein. Die Argumente geben Sie beim Ausführen ein.

Um eine vorhandene View oder Routine zu ändern, öffnen Sie mit {explorer.ddl} die DDL und wählen Sie **DDL in Konsole** aus. Bearbeiten Sie das SQL in der Konsole und führen Sie es aus.

## Änderungen an großen Tabellen

Wenn Sie die Struktur einer großen Tabelle ändern, können andere Benutzer die Tabelle möglicherweise erst wieder verwenden, wenn die Änderung abgeschlossen ist. Vor dem Ausführen einer solchen Änderung wird eine [Warnung](safe-changes#risky) angezeigt.
