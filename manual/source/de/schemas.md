# Tabellen und Schemas

## Tabelle ändern
where: Rechtsklick auf eine Tabelle > Tabelle ändern
key: explorer.modify

Spalten, Indizes und Fremdschlüssel ändern Sie auf getrennten Tabs. Unten wird das SQL für die Änderungen angezeigt. Um eine Tabelle zu erstellen, klicken Sie mit der rechten Maustaste auf ein Schema und wählen Sie **Neue Tabelle**. Dafür wird derselbe Dialog verwendet.

![Eine neue Spalte und die Anweisung, die sie hinzufügt](modify-table)

SQLite kann nicht alle Teile einer vorhandenen Tabelle ändern. In diesem Fall erstellt ripgrip eine neue Tabelle, kopiert die Zeilen und ersetzt damit die alte Tabelle.

## Objekte umbenennen, leeren und löschen
key: explorer.rename explorer.drop

ripgrip zeigt das SQL an und fragt nach, bevor es ausgeführt wird. Um mehrere Objekte zu löschen, wählen Sie zuerst alle aus. Die Reihenfolge beim Löschen richtet sich nach den Fremdschlüsseln.

## Views und Routinen

**Neue View in Konsole** öffnet eine Konsole mit einer Anweisung, die eine View erstellt. **In Konsole aufrufen** erstellt eine Anweisung, die die Routine aufruft. Die Argumente geben Sie beim Ausführen ein.

Um eine View oder Routine zu ändern, öffnen Sie mit {explorer.ddl} ihre DDL und wählen Sie **DDL in Konsole**. Bearbeiten Sie dann die Anweisung und führen Sie sie aus.

## Änderungen an großen Tabellen

Bevor eine Änderung ausgeführt wird, die andere Benutzer blockieren würde, zeigt ripgrip eine [Warnung](safe-changes#risky) an.
