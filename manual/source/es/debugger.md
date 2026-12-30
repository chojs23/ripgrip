# Depurador

Con el depurador puede ejecutar funciones, procedimientos y triggers de PL/pgSQL línea por línea y comprobar sus variables.

## Requisitos
for: PostgreSQL

El servidor necesita la extensión `pldbgapi`. Por lo general, usted necesita permisos de superusuario para instalarla.

```sql
CREATE EXTENSION pldbgapi;
```

La mayoría de los instaladores de PostgreSQL incluyen la extensión. En la nube, la mayoría de las bases de datos no la admiten.

## Depurar una rutina
where: Clic derecho en una rutina > Depurar
key: debug.resume

1. Haga clic junto a un número de línea para poner un punto de interrupción.
2. Revise el SQL que llama a la rutina y complete los argumentos. Para un trigger, escriba una sentencia que lo active.
3. Pulse {debug.resume}.

La rutina se detiene en el primer punto de interrupción. Debajo verá las variables, cuyos valores puede cambiar, y la pila de llamadas.

| | |
| --- | --- |
| {debug.over} | Ir a la línea siguiente |
| {debug.into} | Entrar en la rutina llamada |
| {debug.out} | Salir de la rutina |
| {debug.caret} | Ejecutar hasta el cursor |
| {debug.resume} | Ejecutar hasta el siguiente punto de interrupción |
| {debug.stop} | Detener |

Si marca **Deshacer los cambios al terminar**, ripgrip hace rollback de todos los cambios de la rutina.

: El depurador no muestra las variables de tipo record. No puede ejecutar procedimientos que contienen `COMMIT` con la opción de deshacer.
