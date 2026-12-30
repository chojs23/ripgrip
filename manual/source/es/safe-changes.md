# Confirmar y deshacer cambios

## Solo lectura y confirmación
where: Origen de datos > Opciones

**Solo lectura** bloquea todos los cambios. **Preguntar antes de cambiar** muestra cada cambio y lo ejecuta solo si usted lo confirma. La
tecla {=enter} no ejecuta el cambio.

![La confirmación antes de un UPDATE](ask)

Recomendamos activar una de estas opciones en las bases de datos de producción.

## Avisos antes de sentencias peligrosas
menu: ripgrip > Configuración

ripgrip pide confirmación antes de ejecutar estas sentencias, sean cuales sean las opciones del origen de datos:

- `UPDATE` y `DELETE` sin `WHERE`
- sentencias que eliminan datos, como `DROP` y `TRUNCATE`
- cambios de estructura que bloquean una tabla grande

![La confirmación antes de eliminar una tabla](risk)

Sitúe el puntero sobre **?** para ver los detalles y las alternativas, como `CREATE INDEX CONCURRENTLY`. Para desactivar los avisos,
desmarque **Preguntar antes de cambios de esquema peligrosos** en la configuración.

: Los avisos de bloqueo están disponibles para PostgreSQL, MySQL y SQL Server. En las demás bases de datos, ripgrip solo avisa de la
pérdida de datos. Si ejecuta un archivo `.sql` completo, no hay avisos.

## Deshacer cambios ejecutados
menu: Ejecutar > Deshacer cambios ejecutados
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

ripgrip conserva durante 7 días las filas anteriores de una sentencia `UPDATE` o `DELETE`. Elija la sentencia en la lista, revise las
filas y deshaga el cambio.

![Tres filas de un UPDATE que recuperarían su ciudad anterior](undo)

Si unas filas han vuelto a cambiar desde entonces, ripgrip no las restaura, a menos que usted marque la opción para incluirlas.

: Puede deshacer sentencias individuales en tablas con clave primaria, hasta 10 000 filas o 32 MB. No puede deshacer `TRUNCATE`, `DROP` ni
la eliminación de filas a través de una clave foránea. Si ripgrip no ha podido conservar las filas anteriores, verá un mensaje en la
salida.

Las filas anteriores están en un archivo de su equipo que solo usted puede leer. Si desmarca **Guardar filas anteriores para deshacer** en
la configuración, ripgrip las elimina.
