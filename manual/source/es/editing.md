# Editar datos

Puede editar los datos directamente en las tablas y en los resultados de las consultas. Los cambios no se guardan en la base de datos hasta que los envía.

![Una fila modificada, una eliminada y una nueva](edit-pending)

Las celdas modificadas se muestran en azul, las filas eliminadas en gris y las filas nuevas en verde.

## Editar celdas

Haga doble clic en una celda, o selecciónela y pulse {=enter}. Introduzca un valor y pulse {=tab} para pasar a la celda siguiente. Si selecciona varias celdas y escribe un valor, este se introduce en todas las celdas seleccionadas.

También puede seleccionar celdas o filas y usar los siguientes atajos:

| | |
| --- | --- |
| {data.null} | Asignar NULL |
| {data.default} | Asignar el valor predeterminado de la columna |
| {data.choose} | Seleccionar de una lista (claves foráneas, enumeraciones, booleanos) |
| {data.sql} | Introducir una expresión SQL como `now()` |
| {data.clone} | Clonar la fila |
| {data.delete} | Eliminar las filas seleccionadas |
| {=secondary-z} | Deshacer el último cambio |

Haga clic con el botón derecho en una celda para generar un UUID, guardar el valor en un archivo o cargar un valor desde un archivo.

## Pegar desde una hoja de cálculo

Puede pegar celdas que haya copiado en Excel o en un programa similar. Seleccione la primera celda del rango de destino y pulse {=secondary-v}. Si no hay suficientes filas, se agregan filas nuevas.

## Enviar cambios
key: run

1. Haga clic en **Previsualizar cambios pendientes** y revise el SQL.
2. Haga clic en la flecha verde o pulse {run}.

Todos los cambios se guardan en una sola transacción.

![Las sentencias de los cambios anteriores](edit-preview)

Si otro usuario ha modificado la misma celda después de que se cargaran los datos, se le pregunta qué valor desea guardar.

![Una celda con dos valores nuevos](edit-newer)

Para descartar todos los cambios que no ha enviado, haga clic en **Revertir cambios**.

## Limitaciones

No se pueden editar los siguientes datos:

- Vistas
- Resultados que leen de varias tablas
- Resultados que no incluyen la clave primaria de la tabla
- Columnas calculadas

En una tabla sin clave primaria no se pueden editar las filas cuyos valores coinciden en todas las columnas con los de otra fila.
