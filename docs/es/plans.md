# Planes de ejecución

Un plan de ejecución describe el orden y los métodos con los que la base de datos procesa una consulta.

## Mostrar un plan
menu: Ejecutar > Plan de ejecución
key: explain

El plan de la sentencia en la que se encuentra el cursor se muestra en forma de árbol. La consulta en sí no se ejecuta, por lo que todos los números son estimaciones.

![El plan de una consulta en SQLite](plan)

Los pasos más internos del árbol se ejecutan primero. En la mayoría de las bases de datos también se muestran el costo, el número de filas y el porcentaje del total de cada paso.

## Medir una consulta
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, DuckDB

Para ver el número real de filas y los tiempos reales, haga clic en la flecha situada junto al botón del plan y seleccione **Ejecutar, medir y deshacer**.

: El rollback no restablece los valores de las secuencias. Tampoco se deshacen las acciones que una función realiza fuera de la base de datos.
