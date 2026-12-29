# Editor SQL
Sugerencias, revisión y atajos para escribir SQL. El editor conoce las tablas de la base de datos y el dialecto del servidor.

## Sugerencias
key: editor.complete

Las sugerencias aparecen al escribir. {=enter} o {=tab} acepta una. Se recorren con las flechas, o con {=ctrl-n} y {=ctrl-p}.

![Joins sugeridos después de JOIN](completion)

Además de nombres y palabras clave, hay:

- joins completos, a partir de las claves foráneas
- todas las columnas, después de un alias y un punto
- una fila completa, después de `INSERT INTO customers`
- bases de datos, después de `USE`

## Plantillas
menu: Código > Plantillas de sentencias

Escriba `sel` y acepte la sugerencia para `SELECT * FROM`. {=tab} pasa al siguiente hueco.

![La lista de plantillas](templates)

Para crear una propia, seleccione SQL y elija **Guardar como plantilla…** en el menú **Código**. Los huecos se escriben `${name}`, y en
`${selected}` va el texto seleccionado.

Algunas plantillas se escriben detrás de un nombre. Convierten `orders.from` en `SELECT * FROM orders`, y `total.between` en una condición.

| Detrás de | Plantillas |
| --- | --- |
| una tabla | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| una columna | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## Revisión y correcciones
key: editor.changes editor.next-problem

Una línea ondulada marca un problema: un nombre que no existe, `= NULL`, un `DELETE` sin `WHERE` y 35 más. {editor.changes} muestra cómo
arreglarlo. {editor.next-problem} lleva al siguiente.

![Un nombre incorrecto, y la sugerencia para cambiarlo](editor-fixes)

{editor.changes} también sirve donde no hay ningún problema. Reemplaza `*` por todas las columnas, mueve una subconsulta a `WITH` o
convierte una serie de `OR` en `IN`.

Cada tipo de problema se puede desactivar en **Configuración** > **Revisión de SQL**. El panel **Problemas** los lista todos para la pestaña
abierta.

## Consultar un nombre e ir a él
key: editor.describe editor.definition

Pase el puntero sobre un nombre, o pulse {editor.describe}, para saber qué es: las columnas de una tabla, el tipo de una columna, los
argumentos de una función. {editor.definition} va al lugar del que procede. {editor.data} abre los datos de la tabla.

{editor.next-usage} va al siguiente lugar con el mismo nombre. {editor.rename} cambia el nombre de un alias, una columna o una tabla en toda la
sentencia. La base de datos no cambia.

## Formatear
menu: Código > Formatear SQL
key: editor.format

```sql
select id,total from orders where status='paid' and total>100
```

se convierte en

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![La página Formato SQL de la configuración](settings-format)

La configuración tiene 19 opciones, con un ejemplo que cambia al probarlas.

## Editar más rápido

| | |
| --- | --- |
| {editor.duplicate} | Duplicar la línea o la selección |
| {editor.delete-line} | Eliminar la línea |
| {editor.move-line-up} {editor.move-line-down} | Mover la línea |
| {editor.comment} | Convertir las líneas en comentario, o al revés |
| {editor.next-occurrence} | Seleccionar la siguiente palabra igual, para tener varios cursores a la vez |
| {editor.columns} | Seleccionar un bloque de columnas |
| {editor.extend} {editor.shrink} | Seleccionar más o menos: palabra, condición, cláusula, sentencia |
| {editor.surround} | Rodear la selección con algo, como `coalesce( )` o `CASE` |
| {paste-earlier} | Pegar algo copiado antes |

## Scripts largos

{editor.statements} lista todas las sentencias del script. {editor.next-statement} va a la siguiente. La flecha junto a una línea la
contrae. Las líneas entre `-- region` y `-- endregion` se contraen juntas.
