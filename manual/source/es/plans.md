# Planes de ejecución
Un plan muestra cómo obtiene el servidor las filas de una consulta y por qué tarda lo que tarda.

## Ver el plan de una consulta
menu: Ejecutar > Plan de ejecución
key: explain

El plan de la sentencia donde está el cursor se abre en forma de árbol. La consulta no se ejecuta, así que todos los números son estimaciones.

![El plan de una consulta en SQLite](plan)

Se lee de dentro hacia fuera: las líneas más profundas se ejecutan primero. En la mayoría de los servidores figuran también el costo y el
número de filas de cada paso. El paso que se lleva casi todo el tiempo destaca por su proporción.

## Medir una consulta

En la flecha junto al botón del plan está **Ejecutar, medir y deshacer**. Ejecuta la sentencia de verdad, muestra las filas y los tiempos
reales, y luego hace rollback. También funciona con `UPDATE` y `DELETE`.

for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

: El rollback no recupera los números que ya entregó una secuencia, ni deshace lo que una función hizo fuera de la base de datos.
