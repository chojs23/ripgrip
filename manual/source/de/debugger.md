# Debugger

Mit dem Debugger können Sie Funktionen, Prozeduren und Trigger in PL/pgSQL zeilenweise ausführen und ihre Variablen prüfen.

## Voraussetzungen
for: PostgreSQL

Auf dem Server muss die Erweiterung `pldbgapi` installiert sein. Für die Installation sind in der Regel Superuser-Rechte erforderlich.

```sql
CREATE EXTENSION pldbgapi;
```

Die Erweiterung ist in den meisten Installationsprogrammen für PostgreSQL enthalten. Die meisten Cloud-Datenbanken unterstützen sie nicht.

## Routine debuggen
where: Rechtsklick auf eine Routine > Debuggen
key: debug.resume

1. Klicken Sie neben eine Zeilennummer, um einen Haltepunkt zu setzen.
2. Prüfen Sie das SQL, das die Routine aufruft, und tragen Sie die Argumente ein. Bei einem Trigger geben Sie eine Anweisung ein, die ihn auslöst.
3. Drücken Sie {debug.resume}.

Die Routine hält am ersten Haltepunkt an. Unten werden die Variablen und die Aufrufliste angezeigt. Die Werte der Variablen können Sie ändern.

| | |
| --- | --- |
| {debug.over} | Zur nächsten Zeile wechseln |
| {debug.into} | In die aufgerufene Routine wechseln |
| {debug.out} | Routine verlassen |
| {debug.caret} | Bis zum Cursor ausführen |
| {debug.resume} | Bis zum nächsten Haltepunkt ausführen |
| {debug.stop} | Debugging stoppen |

Wenn Sie **Änderungen am Ende zurückrollen** aktivieren, werden alle Änderungen der Routine zurückgerollt.

: Record-Variablen werden nicht angezeigt. Prozeduren, die `COMMIT` enthalten, können mit dieser Option nicht ausgeführt werden.
