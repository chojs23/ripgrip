# Tabellen und Schemas

## Tabelle ändern
where: Rechtsklick auf eine Tabelle > Tabelle ändern
key: explorer.modify

Sie können die Struktur einer Tabelle ändern, ohne SQL zu schreiben. Nehmen Sie die Änderungen auf den Tabs für Spalten, Indizes, Fremdschlüssel und Prüfregeln vor. Unten sehen Sie das SQL, das ausgeführt wird. Sie können es dort auch bearbeiten.

![Eine neue Spalte und die Anweisung, die sie hinzufügt](modify-table)

Um eine Tabelle zu erstellen, klicken Sie mit der rechten Maustaste auf ein Schema und wählen Sie **Neue Tabelle…** aus.

In SQLite und DuckDB lassen sich einige Teile einer vorhandenen Tabelle nicht direkt ändern. In diesem Fall erstellt ripgrip eine neue Tabelle mit den Änderungen, kopiert die Daten und ersetzt die alte Tabelle durch die neue.

## Objekte umbenennen, leeren und löschen
key: explorer.rename explorer.drop

Wenn Sie ein Objekt umbenennen, leeren oder löschen, wird zuerst ein Bestätigungsfenster mit dem SQL angezeigt.

Sie können auch mehrere Objekte auswählen und gemeinsam löschen oder mehrere Tabellen gemeinsam leeren. Die Reihenfolge richtet sich nach den Fremdschlüsseln.

## Views, Routinen und Trigger

Views, Routinen, Trigger und andere Objekte werden als SQL geschrieben.

- Um ein Objekt zu erstellen, klicken Sie mit der rechten Maustaste auf ein Schema und wählen Sie unter **Neu in Konsole** den Objekttyp aus. Um einen Trigger zu erstellen, klicken Sie mit der rechten Maustaste auf die Tabelle und wählen Sie **Neuer Trigger in Konsole** aus.
- Um ein Objekt zu ändern, wählen Sie es aus und öffnen Sie mit {explorer.ddl} die DDL. Bearbeiten Sie das SQL und klicken Sie auf **Übernehmen**.
- Um die Kommentare einer View und ihrer Spalten oder einer Routine zu ändern, klicken Sie mit der rechten Maustaste darauf und wählen Sie **Ändern…** aus. Dies ist für PostgreSQL, SQL Server und die Routinen von MySQL und MariaDB verfügbar.
- Um eine Routine aufzurufen, klicken Sie mit der rechten Maustaste darauf und wählen Sie **In Konsole aufrufen** aus. Die Argumente geben Sie beim Ausführen ein.

: Die Definitionen von Redshift-Objekten können nicht bearbeitet werden.

## Änderungen an großen Tabellen

Wenn Sie die Struktur einer großen Tabelle ändern, können andere Benutzer die Tabelle möglicherweise erst wieder verwenden, wenn die Änderung abgeschlossen ist. Vor dem Ausführen einer solchen Änderung wird eine [Warnung](safe-changes#risky) angezeigt.
