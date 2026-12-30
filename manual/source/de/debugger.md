# Debugger

Mit dem Debugger können Sie Funktionen, Prozeduren und Trigger in PL/pgSQL zeilenweise ausführen und ihre Variablen prüfen.

## Voraussetzungen
for: PostgreSQL

Der Server braucht die Erweiterung `pldbgapi`. Auf den meisten Servern benötigen Sie Superuser-Rechte, um sie zu installieren.

```sql
CREATE EXTENSION pldbgapi;
```

Die meisten Installationsprogramme für PostgreSQL enthalten die Erweiterung. Cloud-Datenbanken unterstützen sie meist nicht.

## Routine debuggen
where: Rechtsklick auf eine Routine > Debuggen
key: debug.resume

1. Klicken Sie neben eine Zeilennummer, um einen Haltepunkt zu setzen.
2. Prüfen Sie das SQL, das die Routine aufruft, und tragen Sie die Argumente ein. Bei einem Trigger geben Sie eine Anweisung ein, die ihn auslöst.
3. Drücken Sie {debug.resume}.

Die Routine hält am ersten Haltepunkt an. Unter dem Code sehen Sie die Variablen und die Aufrufliste. Die Werte der Variablen können Sie ändern.

| | |
| --- | --- |
| {debug.over} | Zur nächsten Zeile wechseln |
| {debug.into} | In die aufgerufene Routine wechseln |
| {debug.out} | Routine verlassen |
| {debug.caret} | Bis zum Cursor ausführen |
| {debug.resume} | Bis zum nächsten Haltepunkt ausführen |
| {debug.stop} | Debugging stoppen |

Wenn Sie **Änderungen am Ende zurückrollen** aktivieren, rollt ripgrip alle Änderungen der Routine zurück.

: Record-Variablen zeigt der Debugger nicht an. Prozeduren, die `COMMIT` enthalten, können Sie mit dieser Option nicht ausführen.
