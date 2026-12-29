# Tabellen und Schemas
Die Struktur im Dialog anlegen und ändern. Das SQL sehen Sie, bevor es läuft.

## Eine Tabelle ändern
where: Rechtsklick auf eine Tabelle > Tabelle ändern
key: explorer.modify

Spalten, Indizes und Fremdschlüssel haben je einen Tab. Das SQL unten zeigt immer den Unterschied zur Tabelle, wie sie jetzt ist. **Neue Tabelle…** im Menü eines Schemas öffnet denselben Dialog.

![Eine neue Spalte und die Anweisung, die sie hinzufügt](modify-table)

SQLite kann nicht alles an einer Tabelle ändern. Wo es nicht geht, legt ripgrip eine neue Tabelle an, kopiert die Zeilen und tauscht die beiden aus.

## Umbenennen, leeren und löschen
key: explorer.rename explorer.drop

Auch hier sehen Sie das SQL und werden gefragt, bevor es läuft. Um mehrere Objekte zu löschen, wählen Sie sie vorher aus. ripgrip findet eine Reihenfolge, die die Fremdschlüssel zulassen.

## Views und Routinen

**Neue View in Konsole** öffnet eine Konsole mit einer Vorlage. **In Konsole aufrufen** schreibt den Aufruf einer Routine und fragt beim Ausführen nach den Argumenten.

Um eine View oder Routine zu ändern, öffnen Sie mit {explorer.ddl} ihre DDL, wählen **DDL in Konsole** und führen die neue Fassung aus.

## Bevor eine große Tabelle geändert wird

Müssten andere wegen einer Änderung warten, [fragt ripgrip vorher](safe-changes#risky).
