# Tablas y esquemas

## Modificar una tabla
where: Clic derecho en una tabla > Modificar tabla
key: explorer.modify

Puede modificar la estructura de una tabla sin escribir SQL. Realice los cambios en las pestañas de las columnas, los índices y las claves foráneas. En la parte inferior se muestra el SQL que se va a ejecutar.

![Una columna nueva y la sentencia que la agrega](modify-table)

Para crear una tabla, haga clic con el botón derecho en un esquema y seleccione **Nueva tabla…**. Se abre la misma ventana que para modificar una tabla.

SQLite no permite modificar directamente algunas partes de una tabla existente. En ese caso, ripgrip crea una tabla nueva con los cambios, copia los datos y reemplaza la tabla anterior por la nueva.

## Renombrar, vaciar y eliminar
key: explorer.rename explorer.drop

Al renombrar, vaciar o eliminar un objeto, primero se muestra una ventana de confirmación con el SQL.

También puede seleccionar varios objetos y eliminarlos a la vez. En este caso, se eliminan en el orden que exigen las claves foráneas.

## Vistas y rutinas

Las vistas y las rutinas se escriben como SQL en una consola. Haga clic en ellas con el botón derecho en el explorador para usar los siguientes comandos:

- **Nueva vista en consola** inserta en una consola una sentencia que crea una vista.
- **Llamar en consola** inserta en una consola una sentencia que llama a la rutina. Los argumentos se introducen al ejecutarla.

Para modificar una vista o una rutina existente, pulse {explorer.ddl} para abrir su DDL y seleccione **DDL a la consola**. Edite el SQL en la consola y ejecútelo.

## Cambios en tablas grandes

Al modificar la estructura de una tabla grande, es posible que otros usuarios no puedan usar la tabla hasta que finalice el cambio. Antes de ejecutar un cambio de este tipo se muestra un [aviso](safe-changes#risky).
