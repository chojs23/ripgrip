# Datos de prueba

where: Clic derecho en una tabla > Generar datos de prueba
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

Puede llenar una tabla con filas generadas que respetan los tipos y las restricciones de sus columnas.

![Valores para cada columna de una tabla](test-data)

ripgrip elige el tipo de contenido según el nombre de la columna, por ejemplo nombres, correos electrónicos, ciudades o fechas. En cada
columna puede cambiarlo y definir el porcentaje de valores NULL. Los nombres pueden ser ingleses o coreanos.

Las claves foráneas usan valores de filas existentes, por lo que debe llenar primero la tabla a la que hacen referencia. ripgrip no repite
valores en las columnas únicas.

: Puede agregar hasta 1 000 000 de filas en una transacción. Si una restricción `CHECK` o un trigger rechaza una fila, ripgrip no agrega
ninguna.
