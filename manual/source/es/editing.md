# Editar datos
Los cambios se quedan en la ventana hasta que se envían. Entonces se escriben todos o ninguno.

![Una fila modificada, una eliminada y una nueva](edit-pending)

Las celdas azules están modificadas, las filas grises se van a eliminar y las verdes son nuevas.

## Cambiar celdas

Haga doble clic en una celda, o pulse {=enter} y escriba. {=tab} pasa a la celda siguiente. Para poner un mismo valor en muchas celdas,
selecciónelas antes.

| | |
| --- | --- |
| {data.null} | Asignar NULL |
| {data.default} | Asignar el valor predeterminado de la columna |
| {data.choose} | Elegir de una lista, con claves foráneas, enums y booleanos |
| {data.sql} | Escribir SQL en vez de un valor, como `now()` |
| {data.clone} | Agregar una copia de la fila |
| {data.delete} | Eliminar las filas seleccionadas |
| {=secondary-z} | Deshacer el último cambio |

El menú contextual también genera un UUID, carga una celda desde un archivo y la guarda en uno.

## Pegar de una hoja de cálculo

Copie celdas en Excel o en otra tabla y pulse {=secondary-v}. Rellenan la tabla a partir de la celda seleccionada, y se agregan las filas que
falten.

## Enviar
key: run

**Previsualizar cambios pendientes** muestra el SQL. La flecha verde, o {run}, lo envía en una sola transacción.

![Las sentencias de los cambios de arriba](edit-preview)

Si entretanto otra persona ha cambiado una de las celdas, ripgrip pregunta qué valor vale:

![Una celda con dos valores nuevos](edit-newer)

**Revertir cambios** descarta lo que no se ha enviado.

## Qué no se puede editar

- Vistas, y resultados que leen de varias tablas
- Resultados sin la clave primaria de su tabla
- Columnas calculadas

Las tablas sin clave primaria sí se pueden editar, siempre que ripgrip pueda distinguir sus filas.
