# Importar y exportar
Entre una base de datos y un archivo, o directamente de una base de datos a otra.

## Exportar filas
where: Botón con una flecha, encima de una tabla o un resultado

Elija un formato y un archivo. ripgrip escribe todas las filas de la consulta, no solo las cargadas. Hay CSV, TSV, Excel, JSON, sentencias
INSERT, Markdown, HTML y XML.

## Copiar filas

{=secondary-c} copia las celdas seleccionadas para una hoja de cálculo. **Copiar filas como**, en el menú contextual, ofrece los demás formatos, y
**Copiar para IN** forma una lista para una condición:

```sql
('Seoul', 'Lyon', 'Osaka')
```

## Importar un archivo
where: Clic derecho en una tabla > Importar archivo

ripgrip lee archivos CSV y hojas de Excel y LibreOffice. Asigna las columnas por su nombre, y lo que no encuentre se corrige a mano. Se
importan todas las filas o ninguna, y los errores indican la línea.

![Un archivo CSV, con una columna de la tabla para cada campo](import)

Para crear una tabla nueva a partir de un archivo, haga clic derecho en un esquema y elija **Importar archivo como tabla nueva…**. Los nombres y
los tipos salen del archivo.

## Formatos CSV propios
menu: Archivo > Formatos CSV

Para archivos con otro delimitador, otras comillas u otra codificación. La muestra de abajo enseña cómo quedará el archivo.

![Un formato con punto y coma](csv-formats)

## Copiar una tabla a otra base de datos
where: Clic derecho en una tabla > Copiar tabla a

Funciona también entre bases de datos de distinto tipo, por ejemplo de PostgreSQL a SQLite. Otra opción es arrastrar la tabla al otro origen de
datos.

Se copian las columnas, la clave primaria y los índices. Las claves foráneas, las restricciones CHECK y los triggers, no.

Un resultado se copia de la misma manera: **Tabla de un origen de datos…**, en su menú de exportación.

## Volcados
where: Clic derecho en un esquema o una tabla > Volcar a archivo SQL

Escribe un archivo `.sql` con la estructura, las filas o ambas cosas. Si `pg_dump` o `mysqldump` están instalados, ripgrip también puede usarlos.
**Restaurar copia de seguridad…** lee esos archivos, y **Ejecutar archivo SQL…** ejecuta cualquier otro script.

## Exportar con filas relacionadas
where: Clic derecho en una fila > Exportar con filas relacionadas

Toma unas pocas filas y todo lo que va con ellas, por ejemplo un pedido con su cliente, sus artículos y los productos. Es útil para
reproducir en su equipo un error de producción.

![Un pedido, con filas de otras tres tablas](related)

Las tablas con la marca pálida son necesarias, porque otras filas hacen referencia a ellas. Las demás son opcionales. En **Enmascarar valores**
se eligen las columnas que reciben valores inventados, como nombres y correos.

: Para PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server y SQLite. ripgrip solo sigue claves foráneas.
