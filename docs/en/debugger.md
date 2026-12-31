# Debugger

You can run functions, procedures and triggers written in PL/pgSQL line by line and check the values of their variables.

## Requirements #prepare
for: PostgreSQL

To use the debugger, the `pldbgapi` extension must be installed on the server. Run the following SQL to install it. On most servers, this requires superuser permissions.

```sql
CREATE EXTENSION pldbgapi;
```

Most PostgreSQL installers include this extension. It is not available on most cloud databases.

## Debug a routine #debug
where: Right-click a routine > Debug
key: debug.resume

1. Click beside a line number to set a breakpoint.
2. Check the SQL that calls the routine and enter the arguments. For a trigger, enter a statement that fires the trigger.
3. Press {debug.resume}.

Execution stops at the first breakpoint, and the variables and the call stack are displayed below the code. You can change the values of the variables. To continue, use the following shortcuts:

| | |
| --- | --- |
| {debug.over} | Go to the next line |
| {debug.into} | Step into the called routine |
| {debug.out} | Step out of the current routine |
| {debug.caret} | Run to the caret |
| {debug.resume} | Run to the next breakpoint |
| {debug.stop} | Stop |

If you select **Undo the changes at the end**, all changes that the routine has made are rolled back when debugging ends.

: Variables of the record type are not displayed. Procedures that contain `COMMIT` cannot be run with the undo option.
