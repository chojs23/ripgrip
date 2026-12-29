# Datos de prueba
Llena una tabla con filas inventadas que respetan sus tipos y reglas.

where: Clic derecho en una tabla > Generar datos de prueba
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

![Valores para cada columna de una tabla](test-data)

ripgrip deduce del nombre de cada columna qué va en ella: nombres, correos, ciudades, fechas. Corríjalo donde no acierte, e indique
cuántos valores deben ser NULL. Los nombres pueden ser ingleses o coreanos.

Las claves foráneas apuntan a filas que existen, así que llene los clientes antes que los pedidos. En las columnas únicas no se
repite ningún valor.

: Hasta 1 000 000 de filas a la vez, en una transacción. Las reglas `CHECK` complicadas y los triggers pueden rechazar las filas. En ese caso no
se agrega ninguna.
