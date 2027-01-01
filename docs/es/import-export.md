# Importar y exportar

## Exportar filas
where: Botón con una flecha, debajo de una tabla o un resultado

Puede guardar una tabla o el resultado de una consulta en un archivo. Seleccione un formato y un archivo para exportar todas las filas, incluidas las que todavía no se han cargado.

Los formatos admitidos son CSV, TSV, Excel, JSON, SQL INSERT, SQL UPDATE, Markdown, HTML y XML. SQL UPDATE está disponible para filas de una sola tabla que incluyan la clave primaria.

Para exportar varias tablas, selecciónelas en el explorador, haga clic en ellas con el botón derecho y seleccione **Exportar datos…**. Cada tabla se guarda como un archivo independiente en la carpeta que elija.

En **Opciones**, al final del menú de exportación, puede añadir los nombres de las columnas, los números de fila o una instrucción `CREATE TABLE` (**Definición de la tabla**), intercambiar filas y columnas u omitir las columnas calculadas. Las mismas opciones se aplican a las filas copiadas.

## Copiar filas

Seleccione las celdas y pulse {=secondary-c} para copiarlas en un formato que se puede pegar en una hoja de cálculo. Para copiarlas en otro formato, haga clic con el botón derecho y seleccione **Copiar filas como**.

Si selecciona **Copiar para IN**, los valores se copian como una lista que puede usar en una condición `IN`.

```sql
('Seoul', 'Lyon', 'Osaka')
```

## Importar un archivo
where: Clic derecho en una tabla > Importar archivo

Puede agregar a una tabla los datos de un archivo CSV o de una hoja de Excel o LibreOffice. Las columnas con el mismo nombre se asignan automáticamente. Las demás se pueden asignar de forma manual.

![Un archivo CSV con una columna de la tabla para cada campo](import)

Si el archivo contiene un error, se muestra el número de línea y no se agrega ninguna fila.

Para crear una tabla nueva a partir de un archivo, haga clic con el botón derecho en un esquema y seleccione **Importar archivo como tabla nueva…**. Los nombres y los tipos de las columnas se determinan a partir del contenido del archivo.

## Formatos CSV
menu: Archivo > Formatos CSV

Puede agregar formatos CSV con un delimitador, un carácter de comillas y una codificación específicos.

![Un formato con punto y coma](csv-formats)

## Copiar una tabla a otra base de datos
where: Clic derecho en una tabla > Copiar tabla a

Puede copiar una tabla a otra base de datos. Las bases de datos pueden ser de tipos distintos, por ejemplo, PostgreSQL y SQLite. También puede arrastrar la tabla a otro origen de datos en el explorador. Si selecciona varias tablas, se copian a la vez.

Junto con los datos se copian las columnas, la clave primaria y los índices. Las claves foráneas, las restricciones CHECK y los triggers no se copian.

Para copiar el resultado de una consulta a otra base de datos, seleccione **Tabla de un origen de datos…** en el menú de exportación del resultado.

## Volcados
where: Clic derecho en un esquema o una tabla > Volcar a archivo SQL

Puede guardar la estructura y los datos de una base de datos en un archivo `.sql`. También es posible guardar solo la estructura, solo los datos o solo las tablas que seleccione. Si `pg_dump` o `mysqldump` está instalado, puede usarlo para crear el volcado.

Para restaurar un volcado, seleccione **Restaurar copia de seguridad…**. Para ejecutar otros scripts SQL, seleccione **Ejecutar archivo SQL…**. Si selecciona varios archivos, se ejecutan por orden de nombre.

Para ejecutar archivos SQL en varias bases de datos, seleccione **Ejecutar** > **Ejecutar archivos SQL…** y añada los archivos y las bases de datos. Las bases de datos se procesan una tras otra. Para volver a usar los mismos archivos y bases de datos, escriba un nombre y haga clic en **Guardar configuración**.

## Exportar con filas relacionadas
where: Clic derecho en una fila > Exportar con filas relacionadas

Al exportar las filas seleccionadas, puede incluir las filas de otras tablas que están vinculadas a ellas mediante claves foráneas. Por ejemplo, si selecciona un pedido, también se exportan su cliente, sus artículos y los productos.

![Un pedido con filas de otras tres tablas](related)

Seleccione en la lista las tablas que desea incluir. Las tablas con una marca de verificación atenuada no se pueden excluir, porque otras filas hacen referencia a ellas.

Si no desea exportar valores como nombres o direcciones de correo electrónico, seleccione las columnas en **Enmascarar valores**. En ese caso, se guardan valores ficticios en lugar de los reales.

: Esta función está disponible para PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, Oracle, SQLite y DuckDB. Solo se incluyen las filas vinculadas mediante claves foráneas.
