# Importar y exportar

## Exportar filas
where: Botón con una flecha, encima de una tabla o un resultado

Elija un formato y un archivo. Se exportan todas las filas de la consulta, no solo las cargadas. Los formatos disponibles son CSV, TSV,
Excel, JSON, SQL INSERT, Markdown, HTML y XML.

## Copiar filas

{=secondary-c} copia las celdas seleccionadas en un formato que se puede pegar en una hoja de cálculo. Para usar otro formato, haga clic
con el botón derecho y elija **Copiar filas como**. **Copiar para IN** copia los valores como lista para una condición `IN`:

```sql
('Seoul', 'Lyon', 'Osaka')
```

## Importar un archivo
where: Clic derecho en una tabla > Importar archivo

Se pueden importar archivos CSV y hojas de Excel o LibreOffice. Las columnas se asignan por su nombre, y las restantes se pueden asignar
manualmente. Si se produce un error, no se importa ninguna fila y ripgrip muestra la línea del error.

![Un archivo CSV con una columna de la tabla para cada campo](import)

Para crear una tabla a partir de un archivo, haga clic con el botón derecho en un esquema y elija **Importar archivo como tabla nueva…**. Los
nombres y los tipos de las columnas se obtienen del archivo.

## Formatos CSV
menu: Archivo > Formatos CSV

Puede crear formatos con otro delimitador, otro tipo de comillas u otra codificación. El ejemplo muestra el resultado de la configuración
actual.

![Un formato con punto y coma](csv-formats)

## Copiar una tabla a otra base de datos
where: Clic derecho en una tabla > Copiar tabla a

Las bases de datos pueden ser de tipos distintos, por ejemplo PostgreSQL y SQLite. También puede arrastrar la tabla al otro origen de
datos.

Se copian las columnas, la clave primaria y los índices. No se copian las claves foráneas, las restricciones CHECK ni los triggers.

Para copiar el resultado de una consulta, abra su menú de exportación y elija **Tabla de un origen de datos…**.

## Volcados
where: Clic derecho en un esquema o una tabla > Volcar a archivo SQL

Un volcado guarda la estructura, las filas o ambas en un archivo `.sql`. Si `pg_dump` o `mysqldump` están instalados, puede usarlos para
crear el volcado. Para restaurar un volcado, elija **Restaurar copia de seguridad…**. Para ejecutar otros scripts, elija **Ejecutar archivo
SQL…**.

## Exportar con filas relacionadas
where: Clic derecho en una fila > Exportar con filas relacionadas

Este comando exporta las filas seleccionadas junto con las filas vinculadas a ellas mediante claves foráneas. En el caso de un pedido, son
el cliente, los artículos del pedido y los productos. De este modo se puede copiar una pequeña parte de una base de datos de producción a
una base de datos de prueba.

![Un pedido con filas de otras tres tablas](related)

Las tablas con una marca atenuada son necesarias porque otras filas hacen referencia a ellas. Las demás tablas se pueden elegir. Si
selecciona columnas en **Enmascarar valores**, sus valores se reemplazan por nombres, correos electrónicos u otros datos ficticios.

: Disponible para PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server y SQLite. Solo se siguen las claves foráneas.
