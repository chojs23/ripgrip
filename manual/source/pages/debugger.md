# Debugger
Runs a PL/pgSQL function step by step, with its variables.

## Before the first time #prepare
for: PostgreSQL

The server needs the extension `pldbgapi`, and you usually have to be a superuser:

```sql
CREATE EXTENSION pldbgapi;
```

It is part of many installers, but not of most cloud databases.

## Debug a routine #debug
where: Right-click a routine > Debug
key: debug.resume

1. Click beside a line number to set a breakpoint.
2. Check the SQL that calls the routine, and fill in the arguments. For a trigger, write a statement that fires it.
3. Press {debug.resume}.

It stops at the first breakpoint. The variables and the call stack are below, and you can give a variable another value.

| | |
| --- | --- |
| {debug.over} | Next line |
| {debug.into} | Into the routine that this line calls |
| {debug.out} | Out of this one again |
| {debug.caret} | On to the caret |
| {debug.resume} | On to the next breakpoint |
| {debug.stop} | Stop |

With **Undo the changes at the end**, everything that the routine wrote is rolled back.

: Record variables are not shown. A procedure with its own `COMMIT` can't run with the undo.
