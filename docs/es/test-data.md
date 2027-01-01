# Datos de prueba

where: Clic derecho en una tabla > Generar datos de prueba
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, Oracle, SQLite, DuckDB, ClickHouse

Puede agregar a una tabla datos de prueba generados. Los datos se ajustan a los tipos y las restricciones de las columnas.

![Valores para cada columna de una tabla](test-data)

El tipo de valor, por ejemplo, un nombre, un correo electrónico, una ciudad o una fecha, se selecciona automáticamente según el nombre de la columna. Puede cambiar el tipo de valor y el porcentaje de valores NULL de cada columna. Los nombres se pueden generar en inglés o en coreano.

Las columnas de clave foránea se rellenan con valores que existen en la tabla a la que hacen referencia. Si esa tabla está vacía, agregue primero datos a ella. En las columnas únicas no se repite ningún valor.

: Puede agregar hasta 1 000 000 de filas a la vez. Todas las filas se agregan en una sola transacción, por lo que, si una restricción `CHECK` o un trigger provoca un error, no se agrega ninguna fila.
