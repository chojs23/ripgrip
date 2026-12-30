# Confirmar y deshacer cambios

## Solo lectura y confirmación
where: Origen de datos > Opciones

**Solo lectura** bloquea todos los cambios. **Preguntar antes de cambiar** muestra cada cambio y lo ejecuta solo después de la
confirmación. La tecla {=enter} no ejecuta el cambio.

![La confirmación antes de un UPDATE](ask)

Se recomienda activar una de estas opciones en las bases de datos de producción.

## Avisos antes de sentencias peligrosas
menu: ripgrip > Configuración

ripgrip pide siempre confirmación antes de ejecutar estas sentencias:

- `UPDATE` y `DELETE` sin `WHERE`
- sentencias que eliminan datos, como `DROP` y `TRUNCATE`
- cambios de estructura que bloquean una tabla grande

![La confirmación antes de eliminar una tabla](risk)

Sitúe el puntero sobre **?** para ver los detalles y las alternativas, como `CREATE INDEX CONCURRENTLY`. Para desactivar los avisos,
desmarque **Preguntar antes de cambios de esquema peligrosos** en la configuración.

: Los avisos de bloqueo están disponibles para PostgreSQL, MySQL y SQL Server. En las demás bases de datos, ripgrip solo avisa de la
pérdida de datos. Al ejecutar un archivo `.sql` completo no se muestran avisos.

## Deshacer cambios ejecutados
menu: Ejecutar > Deshacer cambios ejecutados
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

Al ejecutar una sentencia `UPDATE` o `DELETE`, ripgrip conserva las filas anteriores durante 7 días. Elija la sentencia en la lista,
revise las filas y deshaga el cambio.

![Tres filas de un UPDATE que recuperarían su ciudad anterior](undo)

Las filas que se han vuelto a modificar desde entonces no se restauran, a menos que marque la opción correspondiente.

: Se pueden deshacer sentencias individuales en tablas con clave primaria, hasta 10 000 filas o 32 MB. No se pueden deshacer `TRUNCATE`,
`DROP` ni la eliminación de filas a través de una clave foránea. Si no se han podido conservar las filas anteriores, la salida muestra un
mensaje.

Las filas anteriores se guardan en un archivo de su equipo que solo usted puede leer. Si desmarca **Guardar filas anteriores para
deshacer** en la configuración, las filas guardadas se eliminan.
