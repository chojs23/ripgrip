# Tablas y esquemas
La estructura se crea y se cambia en un diálogo, que muestra el SQL antes de ejecutarlo.

## Modificar una tabla
where: Clic derecho en una tabla > Modificar tabla
key: explorer.modify

Columnas, índices y claves foráneas tienen cada uno su pestaña. El SQL de abajo muestra siempre la diferencia con la tabla actual.
**Nueva tabla…**, en el menú de un esquema, abre el mismo diálogo.

![Una columna nueva, y la sentencia que la agrega](modify-table)

SQLite no puede cambiar todas las partes de una tabla. Cuando no puede, ripgrip crea una tabla nueva, copia las filas e intercambia las
dos.

## Renombrar, vaciar y eliminar
key: explorer.rename explorer.drop

Estas acciones también muestran su SQL y preguntan antes de ejecutarlo. Para eliminar varios objetos, selecciónelos antes. ripgrip busca un
orden que permitan las claves foráneas.

## Vistas y rutinas

**Nueva vista en consola** abre una consola con una plantilla. **Llamar en consola** escribe la llamada de una rutina y pide sus argumentos al
ejecutarla.

Para cambiar una vista o una rutina, abra su DDL con {explorer.ddl}, elija **DDL a la consola** y ejecute la versión nueva.

## Antes de cambiar una tabla grande

Si un cambio haría esperar a otros, ripgrip [pregunta antes](safe-changes#risky).
