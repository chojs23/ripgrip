# Debugger

Mit dem Debugger können Sie Funktionen, Prozeduren und Trigger in PL/pgSQL Zeile für Zeile ausführen und die Werte der Variablen prüfen.

## Voraussetzungen
for: PostgreSQL

Für den Debugger muss auf dem Server die Erweiterung `pldbgapi` installiert sein. Um sie zu installieren, führen Sie das folgende SQL aus. Auf den meisten Servern sind dafür Superuser-Rechte erforderlich.

```sql
CREATE EXTENSION pldbgapi;
```

Die Erweiterung ist in den meisten Installationsprogrammen für PostgreSQL enthalten. Bei den meisten Cloud-Datenbanken ist sie nicht verfügbar.

## Routine debuggen
where: Rechtsklick auf eine Routine > Debuggen
key: debug.resume

1. Klicken Sie neben eine Zeilennummer, um einen Haltepunkt zu setzen.
2. Prüfen Sie das SQL, das die Routine aufruft, und geben Sie die Argumente ein. Bei einem Trigger geben Sie eine Anweisung ein, die den Trigger auslöst.
3. Drücken Sie {debug.resume}.

Die Ausführung wird am ersten Haltepunkt angehalten. Unter dem Code werden die Variablen und die Aufrufliste angezeigt. Die Werte der Variablen können Sie ändern. Mit den folgenden Tastenkürzeln setzen Sie die Ausführung fort:

| | |
| --- | --- |
| {debug.over} | Zur nächsten Zeile wechseln |
| {debug.into} | In die aufgerufene Routine wechseln |
| {debug.out} | Aktuelle Routine verlassen |
| {debug.caret} | Bis zum Cursor ausführen |
| {debug.resume} | Bis zum nächsten Haltepunkt ausführen |
| {debug.stop} | Stoppen |

Wenn Sie **Änderungen am Ende zurückrollen** aktivieren, werden beim Beenden des Debuggings alle Änderungen zurückgerollt, die die Routine vorgenommen hat.

: Variablen vom Typ „record“ werden nicht angezeigt. Prozeduren, die `COMMIT` enthalten, können mit dieser Option nicht ausgeführt werden.
