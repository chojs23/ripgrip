# Cambios seguros
Qué evita cambiar lo que no se debe, y qué ayuda si aun así ocurre.

## Solo lectura y preguntas
where: Origen de datos > Opciones

**Solo lectura** no deja pasar ningún cambio. **Preguntar antes de cambiar** muestra lo que está a punto de ocurrir, y {=enter} no lo confirma
por descuido.

![La pregunta antes de un UPDATE](ask)

En una base de datos de producción conviene activar una de las dos.

## Avisos antes de sentencias peligrosas
menu: ripgrip > Configuración

En cualquier origen de datos, ripgrip pregunta antes de ejecutar:

- un `UPDATE` o `DELETE` sin `WHERE`
- una sentencia que pierde datos, como `DROP` o `TRUNCATE`
- un cambio de estructura que bloquearía una tabla grande a los demás

![La pregunta antes de eliminar una tabla](risk)

En **?** hay más detalles, por ejemplo que `CREATE INDEX CONCURRENTLY` no bloquearía a nadie. El aviso se desactiva con
**Preguntar antes de cambios de esquema peligrosos**, en la configuración.

: Los bloqueos se conocen en PostgreSQL, MySQL y SQL Server. En las demás bases de datos solo se avisa de la pérdida de datos. Un archivo `.sql` que se
ejecuta entero no pregunta.

## Deshacer un cambio ya ejecutado
menu: Ejecutar > Deshacer cambios ejecutados
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

Al ejecutar un `UPDATE` o `DELETE`, ripgrip guarda las filas anteriores durante 7 días. Elija la sentencia en la lista, revise las filas y
restáurelas.

![Tres filas de un UPDATE que recuperarían su ciudad anterior](undo)

Si una fila ha vuelto a cambiar desde entonces, ripgrip lo indica y la deja fuera, salvo que se marque.

: Funciona con sentencias sueltas en tablas con clave primaria, hasta 10 000 filas o 32 MB. No sirve para `TRUNCATE`, `DROP` ni las filas que
una clave foránea elimina en cascada. Si las filas no se guardan, la salida lo dice.

Las filas anteriores están en un archivo de su equipo que solo usted puede leer. Al desactivar **Guardar filas anteriores para deshacer** en la
configuración, se dejan de guardar y se eliminan las que hay.
