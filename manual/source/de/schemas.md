# Tabellen und Schemas

## Tabelle ändern
where: Rechtsklick auf eine Tabelle > Tabelle ändern
key: explorer.modify

Der Dialog hat eigene Tabs für Spalten, Indizes und Fremdschlüssel. Unten sehen Sie das SQL für die Änderungen. Um eine Tabelle zu erstellen, klicken Sie mit der rechten Maustaste auf ein Schema und wählen Sie **Neue Tabelle**. Es öffnet sich derselbe Dialog.

![Eine neue Spalte und die Anweisung, die sie hinzufügt](modify-table)

SQLite kann nicht alle Teile einer vorhandenen Tabelle ändern. Wo das nicht geht, erstellt ripgrip eine neue Tabelle, kopiert die Zeilen und ersetzt die alte Tabelle.

## Objekte umbenennen, leeren und löschen
key: explorer.rename explorer.drop

ripgrip zeigt das SQL an und fragt vor dem Ausführen nach. Um mehrere Objekte zu löschen, wählen Sie zuerst alle aus. ripgrip löscht sie in der Reihenfolge, die die Fremdschlüssel erfordern.

## Views und Routinen

**Neue View in Konsole** öffnet eine Konsole mit einer Anweisung, die eine View erstellt. **In Konsole aufrufen** erstellt eine Anweisung, die die Routine aufruft. Beim Ausführen fragt ripgrip nach den Argumenten.

Um eine View oder Routine zu ändern, öffnen Sie mit {explorer.ddl} ihre DDL und wählen Sie **DDL in Konsole**. Bearbeiten Sie dann die Anweisung und führen Sie sie aus.

## Änderungen an großen Tabellen

Würde eine Änderung andere Benutzer blockieren, zeigt ripgrip vor dem Ausführen eine [Warnung](safe-changes#risky) an.
