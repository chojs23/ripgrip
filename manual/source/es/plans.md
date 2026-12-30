# Planes de ejecución

## Mostrar un plan
menu: Ejecutar > Plan de ejecución
key: explain

Este comando muestra en forma de árbol el plan de la sentencia en la que está el cursor. La base de datos no ejecuta la consulta, por lo
que todos los números son estimaciones.

![El plan de una consulta en SQLite](plan)

Los pasos del nivel más profundo se ejecutan primero. En la mayoría de las bases de datos, el árbol muestra también el costo, el número de
filas y la proporción del total de cada paso.

## Medir una consulta
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

Haga clic en la flecha situada junto al botón del plan y elija **Ejecutar, medir y deshacer**. ripgrip ejecuta la sentencia, mide las
filas y los tiempos reales y hace rollback. También puede usar este comando con `UPDATE` y `DELETE`.

: El rollback no devuelve los valores de las secuencias ni deshace lo que una función ha hecho fuera de la base de datos.
