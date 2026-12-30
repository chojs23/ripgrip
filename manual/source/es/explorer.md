# Explorador de bases de datos

El explorador muestra en forma de árbol las tablas, columnas, claves, índices y rutinas de cada origen de datos.

![Una tabla con sus columnas en el explorador](explorer)

## Abrir objetos
key: explorer

Para abrir los datos de una tabla, haga doble clic en ella o pulse {=enter}. Con {=shift-enter}, los datos se abren junto a la pestaña
actual. {explorer.ddl} muestra el SQL que crea la tabla.

Los demás comandos están en el menú contextual.

![El menú contextual de una tabla](table-menu)

**Nueva sentencia** crea una sentencia `SELECT`, `INSERT` o `UPDATE` con todas las columnas. También puede arrastrar tablas y columnas a
una consola para insertar sus nombres.

## Filtrar
key: explorer.filter

Pulse {explorer.filter} y escriba una parte del nombre. El árbol muestra solo los elementos que coinciden.

![El filtro con el texto cust](explorer-filter)

Si escribe mientras el árbol tiene el foco, la selección pasa al siguiente elemento que coincide, sin filtrar el árbol.

## Elegir bases de datos y esquemas
where: Clic derecho > Elegir esquemas

El número que aparece junto a una base de datos, por ejemplo “3 de 6”, indica cuántos de sus esquemas se muestran. Haga clic en él para
elegir los esquemas. Los esquemas del sistema, como `pg_catalog`, `mysql` y `sys`, están en la lista, pero no se muestran de forma
predeterminada.

![La lista de esquemas de una base de datos](schemas)

Los esquemas que no se muestran tampoco aparecen en [Ir a](search#go-to). Las sugerencias del editor sí los incluyen.

## Opciones de vista

Con el botón del ojo puede mostrar u ocultar las carpetas de tablas y columnas, las carpetas vacías, los tipos y los comentarios.
También puede ordenar las columnas por nombre.

## Actualizar
key: reload

ripgrip carga la estructura una vez y la actualiza después de los cambios que se hacen en ripgrip. Para cargar los cambios hechos con
otros programas, haga clic en el explorador y pulse {reload}.
