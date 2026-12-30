# Explorador de bases de datos

El explorador muestra en forma de árbol las tablas, las columnas, las claves, los índices, los disparadores, las rutinas y otros objetos de los orígenes de datos.

![Una tabla con sus columnas en el explorador](explorer)

## Abrir objetos
key: explorer

Para ver los datos de una tabla, haga doble clic en ella o pulse {=enter}. Para abrirla junto a la pestaña actual, pulse {=shift-enter}. Para ver el SQL que crea la tabla (DDL), pulse {explorer.ddl}.

Haga clic con el botón derecho en una tabla para ver los demás comandos disponibles.

![El menú contextual de una tabla](table-menu)

Con **Nueva sentencia** puede crear una sentencia `SELECT`, `INSERT` o `UPDATE` que contiene todas las columnas. Si arrastra una tabla o una columna a una consola, se inserta su nombre. Para copiar el nombre de una tabla junto con su esquema, pulse {explorer.copy-full-name}.

## Filtrar
key: explorer.filter

Pulse {explorer.filter} y escriba parte de un nombre o solo algunas de sus letras. Por ejemplo, `cstm` encuentra `customers`.

![El filtro con el texto cust](explorer-filter)

También puede buscar un elemento sin filtrar el árbol. Haga clic en el árbol y escriba un nombre para seleccionar el siguiente elemento que coincida.

## Elegir bases de datos y esquemas
where: Clic derecho > Elegir esquemas

Haga clic en el número que aparece junto al nombre de una base de datos y seleccione los esquemas que desea mostrar.

![La lista de esquemas de una base de datos](schemas)

Los esquemas del sistema, como `pg_catalog`, `mysql` y `sys`, están ocultos de forma predeterminada. Si los necesita, selecciónelos en la lista.

Para elegir esquemas por nombre, introduzca un patrón como `app_*, public` en **Esquemas**, en la página [Opciones](data-sources#options) del origen de datos.

Los esquemas ocultos no se cargan, por lo que sus tablas no aparecen en [Ir a](search#go-to). Las sugerencias del editor solo los incluyen en las consolas que usan el esquema.

## Opciones de vista

Haga clic en el botón del ojo para cambiar las siguientes opciones:

- Agrupar las tablas y las columnas en carpetas
- Mostrar las carpetas vacías
- Mostrar los tipos y los comentarios
- Ordenar las columnas por nombre

## Actualizar
key: reload

La estructura de una base de datos se carga la primera vez que se conecta a ella. Si modifica la estructura en ripgrip, el explorador también se actualiza. Si la estructura se ha modificado con otro programa, haga clic en el explorador y pulse {reload} para actualizarlo. Para actualizar un solo esquema o una sola tabla, haga clic en el elemento con el botón derecho y seleccione **Actualizar**.

Si junto a un esquema aparece **solo nombres**, las columnas se cargan tabla por tabla. Para cargarlas todas, haga clic con el botón derecho en el esquema y seleccione **Cargar todas las columnas**.
