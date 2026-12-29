# Debugger
Führt eine PL/pgSQL-Funktion Schritt für Schritt aus und zeigt ihre Variablen.

## Vor dem ersten Mal
for: PostgreSQL

Der Server braucht die Erweiterung `pldbgapi`, und meist müssen Sie Superuser sein:

```sql
CREATE EXTENSION pldbgapi;
```

Vielen Installationspaketen liegt sie bei, den meisten Cloud-Datenbanken nicht.

## Eine Routine debuggen
where: Rechtsklick auf eine Routine > Debuggen
key: debug.resume

1. Klicken Sie neben eine Zeilennummer, um einen Haltepunkt zu setzen.
2. Prüfen Sie das SQL, das die Routine aufruft, und tragen Sie die Argumente ein. Bei einem Trigger schreiben Sie eine Anweisung, die ihn auslöst.
3. Drücken Sie {debug.resume}.

Am ersten Haltepunkt bleibt die Routine stehen. Darunter sehen Sie die Variablen und die Aufrufliste. Einer Variablen können Sie einen anderen Wert geben.

| | |
| --- | --- |
| {debug.over} | Nächste Zeile |
| {debug.into} | Hinein in die Routine, die diese Zeile aufruft |
| {debug.out} | Wieder heraus |
| {debug.caret} | Weiter bis zum Cursor |
| {debug.resume} | Weiter bis zum nächsten Haltepunkt |
| {debug.stop} | Beenden |

Mit **Änderungen am Ende zurückrollen** wird alles, was die Routine geschrieben hat, wieder zurückgerollt.

: Record-Variablen werden nicht angezeigt. Eine Prozedur mit eigenem `COMMIT` läuft nicht, wenn am Ende zurückgerollt werden soll.
