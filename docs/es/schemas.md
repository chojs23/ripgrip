# Tablas y esquemas

## Modificar una tabla
where: Clic derecho en una tabla > Modificar tabla
key: explorer.modify

Puede modificar la estructura de una tabla sin escribir SQL. Realice los cambios en las pestañas de las columnas, los índices, las claves foráneas y las restricciones CHECK. En la parte inferior se muestra el SQL que se va a ejecutar, que también puede editar.

![Una columna nueva y la sentencia que la agrega](modify-table)

Para crear una tabla, haga clic con el botón derecho en un esquema y seleccione **Nueva tabla…**.

SQLite y DuckDB no permiten modificar directamente algunas partes de una tabla existente. En ese caso, ripgrip crea una tabla nueva con los cambios, copia los datos y reemplaza la tabla anterior por la nueva.

## Renombrar, vaciar y eliminar
key: explorer.rename explorer.drop

Al renombrar, vaciar o eliminar un objeto, primero se muestra una ventana de confirmación con el SQL.

También puede seleccionar varios objetos para eliminarlos a la vez, o varias tablas para vaciarlas. Las claves foráneas determinan el orden.

## Vistas, rutinas y disparadores

Las vistas, las rutinas, los disparadores y otros objetos se escriben como SQL.

- Para crear un objeto, haga clic con el botón derecho en un esquema y seleccione el tipo de objeto en **Nuevo en consola**. Para crear un disparador, haga clic con el botón derecho en la tabla y seleccione **Nuevo disparador en consola**.
- Para modificar un objeto, selecciónelo y pulse {explorer.ddl} para abrir su DDL. Edite el SQL y haga clic en **Enviar**.
- Para modificar los comentarios de una vista y sus columnas, o de una rutina, haga clic en ella con el botón derecho y seleccione **Modificar…**. Está disponible para PostgreSQL, SQL Server y las rutinas de MySQL y MariaDB.
- Para llamar a una rutina, haga clic en ella con el botón derecho y seleccione **Llamar en consola**. Los argumentos se introducen al ejecutarla.

: Las definiciones de los objetos de Redshift no se pueden editar.

## Cambios en tablas grandes

Al modificar la estructura de una tabla grande, es posible que otros usuarios no puedan usar la tabla hasta que finalice el cambio. Antes de ejecutar un cambio de este tipo se muestra un [aviso](safe-changes#risky).
