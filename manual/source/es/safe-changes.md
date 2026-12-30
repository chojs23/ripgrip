# Confirmar y deshacer cambios

## Solo lectura y confirmación
where: Origen de datos > Opciones

Para evitar cambios accidentales, puede configurar las siguientes opciones en un origen de datos. Se recomienda activar una de ellas en las bases de datos de producción.

- **Solo lectura** bloquea todos los cambios.
- **Preguntar antes de cambiar** muestra cada cambio y solo lo ejecuta si lo confirma.

![La confirmación antes de un UPDATE](ask)

Para ejecutar la sentencia, haga clic en **Ejecutar**. El botón **Cancelar** está seleccionado de forma predeterminada para evitar que la ejecute por error.

## Avisos antes de sentencias peligrosas
menu: ripgrip > Configuración

Independientemente de las opciones del origen de datos, se muestra una ventana de confirmación antes de ejecutar las siguientes sentencias:

- `UPDATE` y `DELETE` sin `WHERE`
- Sentencias que eliminan datos, como `DROP` y `TRUNCATE`
- Cambios de estructura que bloquean una tabla grande

![La confirmación antes de eliminar una tabla](risk)

Sitúe el puntero sobre **?** para ver los detalles y las alternativas, como `CREATE INDEX CONCURRENTLY`. Si no desea ver estos avisos, desmarque **Preguntar antes de cambios de esquema peligrosos** en la configuración.

: Los avisos sobre bloqueos solo se muestran en PostgreSQL, MySQL y SQL Server. En las demás bases de datos, solo se muestran avisos si se van a eliminar datos. Al ejecutar un archivo `.sql` completo no se muestra ningún aviso.

## Deshacer cambios ejecutados
menu: Ejecutar > Deshacer cambios ejecutados
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

Puede deshacer sentencias `UPDATE` y `DELETE` que ya se han ejecutado. Las filas anteriores se conservan durante 7 días. Seleccione la sentencia en la lista, revise las filas y deshaga el cambio.

![Tres filas de un UPDATE que recuperarían su ciudad anterior](undo)

Las filas que se han vuelto a modificar desde entonces no se restauran. Si también desea restaurarlas, marque la opción correspondiente.

: Solo se pueden deshacer sentencias individuales en tablas con clave primaria. Se conservan hasta 10 000 filas o 32 MB. No se pueden deshacer `TRUNCATE`, `DROP` ni la eliminación de filas a través de una clave foránea. Si no se han podido conservar las filas anteriores, se muestra un mensaje en la salida.

Las filas anteriores se guardan en un archivo de su equipo que solo usted puede leer. Si desmarca **Guardar filas anteriores para deshacer** en la configuración, las filas guardadas se eliminan.
