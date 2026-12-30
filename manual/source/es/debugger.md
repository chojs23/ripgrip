# Depurador

Con el depurador puede ejecutar línea por línea funciones, procedimientos y triggers escritos en PL/pgSQL y comprobar los valores de sus variables.

## Requisitos
for: PostgreSQL

Para usar el depurador, la extensión `pldbgapi` debe estar instalada en el servidor. Ejecute el siguiente SQL para instalarla. En la mayoría de los servidores se necesitan permisos de superusuario.

```sql
CREATE EXTENSION pldbgapi;
```

La mayoría de los instaladores de PostgreSQL incluyen esta extensión. No está disponible en la mayoría de las bases de datos en la nube.

## Depurar una rutina
where: Clic derecho en una rutina > Depurar
key: debug.resume

1. Haga clic junto a un número de línea para poner un punto de interrupción.
2. Revise el SQL que llama a la rutina e introduzca los argumentos. En el caso de un trigger, introduzca una sentencia que lo active.
3. Pulse {debug.resume}.

La ejecución se detiene en el primer punto de interrupción, y las variables y la pila de llamadas se muestran debajo del código. Puede cambiar los valores de las variables. Para continuar, use los siguientes atajos:

| | |
| --- | --- |
| {debug.over} | Ir a la línea siguiente |
| {debug.into} | Entrar en la rutina llamada |
| {debug.out} | Salir de la rutina actual |
| {debug.caret} | Ejecutar hasta el cursor |
| {debug.resume} | Ejecutar hasta el siguiente punto de interrupción |
| {debug.stop} | Detener |

Si marca **Deshacer los cambios al terminar**, al finalizar la depuración se hace rollback de todos los cambios realizados por la rutina.

: Las variables de tipo record no se muestran. Los procedimientos que contienen `COMMIT` no se pueden ejecutar con la opción de deshacer.
