# Debugger

You can run PL/pgSQL functions, procedures and triggers line by line and check their variables.

## Requirements #prepare
for: PostgreSQL

The server needs the `pldbgapi` extension. On most servers, you need superuser rights to install it.

```sql
CREATE EXTENSION pldbgapi;
```

Most PostgreSQL installers include the extension. Most cloud databases do not support it.

## Debug a routine #debug
where: Right-click a routine > Debug
key: debug.resume

1. Click beside a line number to set a breakpoint.
2. Check the SQL that calls the routine and fill in the arguments. For a trigger, enter a statement that fires it.
3. Press {debug.resume}.

The routine stops at the first breakpoint. The variables and the call stack appear below the code. You can change the values of the variables.

| | |
| --- | --- |
| {debug.over} | Go to the next line |
| {debug.into} | Step into the called routine |
| {debug.out} | Step out of the routine |
| {debug.caret} | Run to the caret |
| {debug.resume} | Run to the next breakpoint |
| {debug.stop} | Stop |

If you tick **Undo the changes at the end**, ripgrip rolls back all changes of the routine.

: The debugger does not show record variables. You cannot run procedures that contain `COMMIT` with the undo option.
