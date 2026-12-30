# Tablas y esquemas

## Modificar una tabla
where: Clic derecho en una tabla > Modificar tabla
key: explorer.modify

El cuadro de diálogo tiene pestañas separadas para las columnas, los índices y las claves foráneas. En la parte inferior verá el SQL de
los cambios. Para crear una tabla, haga clic con el botón derecho en un esquema y elija **Nueva tabla…**. Se abre el mismo cuadro de
diálogo.

![Una columna nueva y la sentencia que la agrega](modify-table)

SQLite no puede modificar todas las partes de una tabla existente. En ese caso, ripgrip crea una tabla nueva, copia las filas y reemplaza la
tabla anterior.

## Renombrar, vaciar y eliminar
key: explorer.rename explorer.drop

ripgrip muestra el SQL y pide confirmación antes de ejecutarlo. Para eliminar varios objetos, selecciónelos todos primero. ripgrip los
elimina en el orden que exigen las claves foráneas.

## Vistas y rutinas

**Nueva vista en consola** abre una consola con una sentencia que crea una vista. **Llamar en consola** crea una sentencia que llama a la
rutina. ripgrip pide los argumentos cuando usted la ejecuta.

Para modificar una vista o una rutina, pulse {explorer.ddl} para abrir su DDL y elija **DDL a la consola**. Después, edite y ejecute la
sentencia.

## Cambios en tablas grandes

ripgrip muestra un [aviso](safe-changes#risky) antes de ejecutar un cambio que bloquearía a otros usuarios.
