# Editor SQL

## Sugerencias
key: editor.complete

Las sugerencias se muestran a medida que escribe. Seleccione un elemento con las teclas de flecha o con {=ctrl-n} y {=ctrl-p}, y pulse {=enter} o {=tab} para insertarlo.

![Joins sugeridos después de JOIN](completion)

Además de nombres de tablas, nombres de columnas y palabras clave, se sugieren los siguientes elementos:

- Joins completos basados en las claves foráneas
- Después de un alias y un punto: todas las columnas
- Después de `INSERT INTO customers`: todos los valores de una fila
- Después de `SELECT` o `GROUP BY`: todas las columnas a la vez
- Después de `USE`: nombres de bases de datos
- Después de `::` y en columnas nuevas: tipos de datos

Puede cambiar las sugerencias en **Configuración** > **Editor SQL**, por ejemplo para agregar un alias a los nombres de las tablas o para sugerir solo nombres del esquema actual.

El SQL dentro de una cadena también se colorea y se completa, por ejemplo después de `EXECUTE` o `PREPARE … FROM`. En otras cadenas, escriba `/* language=SQL */` delante.

## Plantillas
menu: Código > Plantillas de sentencias

Con las plantillas puede insertar fragmentos de SQL de uso frecuente escribiendo un nombre corto. Por ejemplo, escriba `sel` y seleccione la plantilla en la lista para insertar `SELECT * FROM`. Si la plantilla contiene marcadores de posición, pulse {=tab} para pasar al siguiente.

![La lista de plantillas](templates)

También puede crear sus propias plantillas.

1. Seleccione el SQL que desea usar como plantilla.
2. Seleccione **Guardar como plantilla…** en el menú **Código**.
3. Escriba los marcadores de posición con el formato `${name}`. `${selected}` se reemplaza por el texto que esté seleccionado al usar la plantilla.

Algunas plantillas se escriben después del nombre de una tabla o de una columna, separadas por un punto. Por ejemplo, `orders.from` se reemplaza por `SELECT * FROM orders`, y `total.between`, por una condición sobre la columna `total`.

| Después de | Plantillas |
| --- | --- |
| una tabla | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| una columna | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## Revisión y correcciones
key: editor.changes editor.next-problem

Los problemas del SQL aparecen subrayados, por ejemplo, los nombres que no existen, `= NULL` y `DELETE` sin `WHERE`.

- Para ver las correcciones disponibles, pulse {editor.changes}.
- Para ir al problema siguiente, pulse {editor.next-problem}.

![Un nombre incorrecto y la sugerencia para cambiarlo](editor-fixes)

También puede pulsar {editor.changes} para modificar SQL que no tiene problemas, por ejemplo:

- Reemplazar `*` por los nombres de todas las columnas
- Mover una subconsulta a `WITH`
- Combinar varias condiciones `OR` en `IN`

Puede desactivar comprobaciones individuales en **Configuración** > **Revisión de SQL**. Los problemas de la pestaña abierta se enumeran en el panel **Problemas**.

## Información y navegación
key: editor.describe editor.definition

Sitúe el puntero sobre un nombre para ver las columnas de una tabla, el tipo de una columna o los argumentos de una función. Para el nombre en el que se encuentra el cursor, puede usar los siguientes atajos:

- {editor.describe}: mostrar información
- {editor.arguments}: mostrar los argumentos de una función
- {editor.definition}: ir a la definición
- {editor.data}: abrir los datos de la tabla
- {editor.next-usage}: ir al siguiente lugar en el que se usa el nombre
- {editor.usages}: buscar el nombre en todas las consolas y archivos
- {editor.rename}: renombrar

Al renombrar un alias, una columna o una tabla, se cambian todas sus apariciones en la sentencia. Los nombres de la base de datos no se modifican.

## Formatear SQL
menu: Código > Formatear SQL
key: editor.format

Puede aplicar saltos de línea y sangrías uniformes al SQL. Si ha seleccionado sentencias, solo se da formato a la selección. De lo contrario, se da formato a todo el texto.

```sql
select id,total from orders where status='paid' and total>100
```

El SQL anterior queda de la siguiente manera:

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![La página Formato SQL de la configuración](settings-format)

Puede cambiar el formato en **Configuración** > **Formato SQL**.

## Atajos de edición

| | |
| --- | --- |
| {editor.duplicate} | Duplicar la línea o la selección |
| {editor.delete-line} | Eliminar la línea |
| {editor.move-line-up} {editor.move-line-down} | Subir o bajar la línea |
| {editor.comment} | Comentar las líneas o quitar el comentario |
| {editor.next-occurrence} | Agregar a la selección la siguiente aparición de la palabra |
| {editor.columns} | Selección en columna |
| {editor.extend} {editor.shrink} | Ampliar o reducir la selección |
| {editor.surround} | Rodear la selección, por ejemplo, con `coalesce( )` o `CASE` |
| {paste-earlier} | Pegar texto copiado anteriormente |

## Macros
menu: Editar > Macros

Puede grabar las pulsaciones de teclas en el editor y repetirlas.

1. Seleccione **Macros** > **Iniciar o detener la grabación de una macro**.
2. Edite el texto con el teclado.
3. Haga clic en **Grabando macro** en la barra de estado e introduzca un nombre para guardar la macro.

Para repetir la última grabación, seleccione **Ejecutar la última macro**. Para ejecutar una macro guardada, seleccione **Ejecutar macro…**.

## Modo Vim

Para usar las teclas de Vim en el editor, active **Modo Vim** en **Configuración** > **Editor SQL**. El modo actual se muestra en la barra de estado.

| | |
| --- | --- |
| `is` `as` | La sentencia SQL en la posición del cursor, por ejemplo, `dis` o `yas` |
| `gc` | Comentar o quitar el comentario; `gcc` para una línea |
| `gd` | Ir a la definición |
| `/` `?` | Buscar hacia delante o hacia atrás |
| `:s` `:%s` | Reemplazar en la línea o en todo el texto |
| `:w` `:q` `:wq` | Guardar, cerrar o guardar y cerrar la pestaña |

En Windows y Linux, `Ctrl+B`, `Ctrl+D`, `Ctrl+F`, `Ctrl+R`, `Ctrl+U` y `Ctrl+V` son teclas de Vim en los modos normal y visual.

## Scripts largos

En un script con muchas sentencias, pulse {editor.statements} para abrir una lista de las sentencias. Para ir a la sentencia siguiente, pulse {editor.next-statement}.

Para contraer una sentencia, haga clic en la flecha situada junto a la línea. Las líneas entre `-- region` y `-- endregion` se pueden contraer juntas.
