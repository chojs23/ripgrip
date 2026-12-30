# Importar y exportar

## Exportar filas
where: Botón con una flecha, encima de una tabla o un resultado

Elija un formato y un archivo. ripgrip exporta todas las filas de la consulta, incluidas las que aún no ha cargado. Los formatos
disponibles son CSV, TSV, Excel, JSON, SQL INSERT, Markdown, HTML y XML.

## Copiar filas

{=secondary-c} copia las celdas seleccionadas en un formato que puede pegar en una hoja de cálculo. Para usar otro formato, haga clic con
el botón derecho y elija **Copiar filas como**. **Copiar para IN** copia los valores como lista para una condición `IN`:

```sql
('Seoul', 'Lyon', 'Osaka')
```

## Importar un archivo
where: Clic derecho en una tabla > Importar archivo

Puede importar archivos CSV y hojas de Excel o LibreOffice. ripgrip asigna las columnas por su nombre, y usted puede asignar las demás. Si
una línea contiene un error, ripgrip la muestra y no importa ninguna fila.

![Un archivo CSV con una columna de la tabla para cada campo](import)

Para crear una tabla a partir de un archivo, haga clic con el botón derecho en un esquema y elija **Importar archivo como tabla nueva…**.
ripgrip toma del archivo los nombres y los tipos de las columnas.

## Formatos CSV
menu: Archivo > Formatos CSV

Puede crear formatos con otro delimitador, otro tipo de comillas u otra codificación. El ejemplo muestra el resultado de la configuración
actual.

![Un formato con punto y coma](csv-formats)

## Copiar una tabla a otra base de datos
where: Clic derecho en una tabla > Copiar tabla a

Las bases de datos pueden ser de tipos distintos, por ejemplo PostgreSQL y SQLite. También puede arrastrar la tabla al otro origen de
datos.

ripgrip copia las columnas, la clave primaria y los índices. No copia las claves foráneas, las restricciones CHECK ni los triggers.

Para copiar el resultado de una consulta, abra su menú de exportación y elija **Tabla de un origen de datos…**.

## Volcados
where: Clic derecho en un esquema o una tabla > Volcar a archivo SQL

Un volcado guarda la estructura, las filas o ambas en un archivo `.sql`. Si ha instalado `pg_dump` o `mysqldump`, puede crear el volcado
con ese programa. Para restaurar un volcado, elija **Restaurar copia de seguridad…**. Los demás scripts se ejecutan con **Ejecutar archivo
SQL…**.

## Exportar con filas relacionadas
where: Clic derecho en una fila > Exportar con filas relacionadas

Este comando exporta las filas seleccionadas y las que están vinculadas a ellas por claves foráneas. En el caso de un pedido, son el
cliente, los artículos del pedido y los productos. Puede usarlo para copiar una pequeña parte de una base de datos de producción a una
base de datos de prueba.

![Un pedido con filas de otras tres tablas](related)

No puede excluir las tablas con una marca atenuada, porque otras filas hacen referencia a ellas. Las demás tablas son opcionales. ripgrip
reemplaza los valores de las columnas elegidas en **Enmascarar valores** por nombres, correos electrónicos u otros datos ficticios.

: La exportación funciona con PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server y SQLite. ripgrip sigue solo las claves foráneas.
