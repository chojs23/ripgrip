# Editor SQL

## Sugerencias
key: editor.complete

La lista de sugerencias se abre al escribir. Seleccione una sugerencia con las teclas de flecha o con {=ctrl-n} y {=ctrl-p}, y pulse
{=enter} o {=tab} para insertarla.

![Joins sugeridos después de JOIN](completion)

Además de nombres y palabras clave, la lista contiene:

- joins completos basados en las claves foráneas
- todas las columnas, después de un alias y un punto
- una fila completa, después de `INSERT INTO customers`
- nombres de bases de datos, después de `USE`

## Plantillas
menu: Código > Plantillas de sentencias

Una plantilla inserta un fragmento de SQL al escribir su nombre. Por ejemplo, `sel` inserta `SELECT * FROM`. Pulse {=tab} para pasar al
siguiente marcador de posición.

![La lista de plantillas](templates)

Para crear una plantilla, seleccione el SQL y elija **Guardar como plantilla…** en el menú **Código**. Los marcadores de posición se
escriben en la forma `${name}`. `${selected}` representa el texto seleccionado.

Algunas plantillas se escriben después de un nombre. `orders.from` se convierte en `SELECT * FROM orders`, y `total.between`, en una
condición sobre `total`.

| Después de | Plantillas |
| --- | --- |
| una tabla | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| una columna | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## Revisión y correcciones
key: editor.changes editor.next-problem

ripgrip subraya los problemas del SQL, como los nombres desconocidos, `= NULL` o `DELETE` sin `WHERE`. En total hay 38 comprobaciones.
Pulse {editor.changes} para ver las correcciones o {editor.next-problem} para ir al problema siguiente.

![Un nombre incorrecto y la sugerencia para cambiarlo](editor-fixes)

{editor.changes} también permite reemplazar `*` por todas las columnas, mover una subconsulta a `WITH` y combinar varias condiciones `OR`
en `IN`.

Las comprobaciones se pueden desactivar una por una en **Configuración** > **Revisión de SQL**. El panel **Problemas** muestra los problemas
de la pestaña abierta.

## Información y navegación
key: editor.describe editor.definition

Sitúe el puntero sobre un nombre o pulse {editor.describe} para ver las columnas de una tabla, el tipo de una columna o los argumentos de
una función. {editor.definition} va a la definición, y {editor.data} abre los datos de la tabla.

{editor.next-usage} va a la siguiente aparición del nombre. {editor.rename} renombra un alias, una columna o una tabla en la sentencia. La
base de datos no se modifica.

## Formatear SQL
menu: Código > Formatear SQL
key: editor.format

Este comando da formato a las sentencias seleccionadas o, si no hay nada seleccionado, a todo el texto.

```sql
select id,total from orders where status='paid' and total>100
```

Resultado:

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![La página Formato SQL de la configuración](settings-format)

El formato se puede cambiar en **Configuración** > **Formato SQL**. La página tiene 19 opciones y un ejemplo que muestra su efecto.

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
| {editor.surround} | Rodear la selección, por ejemplo con `coalesce( )` o `CASE` |
| {paste-earlier} | Pegar del historial del portapapeles |

## Scripts largos

{editor.statements} muestra una lista de las sentencias del script, y {editor.next-statement} va a la sentencia siguiente. Para contraer
una sentencia, haga clic en la flecha situada junto a la línea. Las líneas entre `-- region` y `-- endregion` se pueden contraer juntas.
