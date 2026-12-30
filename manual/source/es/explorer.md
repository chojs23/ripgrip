# Explorador de bases de datos

El explorador muestra en forma de árbol las tablas, las columnas, las claves, los índices y las rutinas de los orígenes de datos.

![Una tabla con sus columnas en el explorador](explorer)

## Abrir objetos
key: explorer

Para ver los datos de una tabla, haga doble clic en ella o pulse {=enter}. Para abrirla junto a la pestaña actual, pulse {=shift-enter}. Para ver el SQL que crea la tabla (DDL), pulse {explorer.ddl}.

Haga clic con el botón derecho en una tabla para ver los demás comandos disponibles.

![El menú contextual de una tabla](table-menu)

Con **Nueva sentencia** puede crear una sentencia `SELECT`, `INSERT` o `UPDATE` que contiene todas las columnas. Si arrastra una tabla o una columna a una consola, se inserta su nombre.

## Filtrar
key: explorer.filter

Puede filtrar el árbol por nombre para mostrar solo los elementos que necesita. Pulse {explorer.filter} y escriba parte de un nombre.

![El filtro con el texto cust](explorer-filter)

También puede buscar un elemento sin filtrar el árbol. Haga clic en el árbol y escriba un nombre para seleccionar el siguiente elemento que coincida.

## Elegir bases de datos y esquemas
where: Clic derecho > Elegir esquemas

Puede elegir qué esquemas se muestran en el explorador. Haga clic en el número que aparece junto al nombre de una base de datos y seleccione los esquemas que desea mostrar. Por ejemplo, “3 de 6” significa que se muestran 3 de los 6 esquemas.

![La lista de esquemas de una base de datos](schemas)

Los esquemas del sistema, como `pg_catalog`, `mysql` y `sys`, están ocultos de forma predeterminada. Si los necesita, selecciónelos en la lista.

Los esquemas ocultos tampoco aparecen en los resultados de [Ir a](search#go-to). En cambio, sí se incluyen en las sugerencias del editor.

## Opciones de vista

Haga clic en el botón del ojo para cambiar las siguientes opciones:

- Agrupar las tablas y las columnas en carpetas
- Mostrar las carpetas vacías
- Mostrar los tipos y los comentarios
- Ordenar las columnas por nombre

## Actualizar
key: reload

La estructura de una base de datos se carga la primera vez que se conecta a ella. Si modifica la estructura en ripgrip, el explorador también se actualiza. Si la estructura se ha modificado con otro programa, haga clic en el explorador y pulse {reload} para actualizarlo.
