# Depurador
Ejecuta una función PL/pgSQL paso a paso y muestra sus variables.

## Antes de la primera vez
for: PostgreSQL

El servidor necesita la extensión `pldbgapi`, y normalmente hay que ser superusuario:

```sql
CREATE EXTENSION pldbgapi;
```

Viene con muchos instaladores, pero no con la mayoría de las bases de datos en la nube.

## Depurar una rutina
where: Clic derecho en una rutina > Depurar
key: debug.resume

1. Haga clic junto a un número de línea para poner un punto de interrupción.
2. Revise el SQL que llama a la rutina y complete los argumentos. Para un trigger, escriba una sentencia que lo active.
3. Pulse {debug.resume}.

Se detiene en el primer punto de interrupción. Debajo están las variables y la pila de llamadas, y se puede dar otro valor a una variable.

| | |
| --- | --- |
| {debug.over} | Línea siguiente |
| {debug.into} | Entrar en la rutina que llama esta línea |
| {debug.out} | Volver a salir de ella |
| {debug.caret} | Seguir hasta el cursor |
| {debug.resume} | Seguir hasta el próximo punto de interrupción |
| {debug.stop} | Detener |

Con **Deshacer los cambios al terminar** se hace rollback de todo lo que escribió la rutina.

: Las variables de tipo record no se muestran. Un procedimiento con su propio `COMMIT` no se puede ejecutar con esa opción.
