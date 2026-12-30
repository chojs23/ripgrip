# Editar datos

ripgrip guarda los cambios en la base de datos cuando usted los envía.

![Una fila modificada, una eliminada y una nueva](edit-pending)

Las celdas modificadas aparecen en azul, las filas eliminadas en gris y las filas nuevas en verde.

## Editar celdas

Haga doble clic en una celda, o selecciónela y pulse {=enter}. Para pasar a la celda siguiente, pulse {=tab}. Si selecciona varias celdas
y escribe un valor, ripgrip lo introduce en todas.

| | |
| --- | --- |
| {data.null} | Asignar NULL |
| {data.default} | Asignar el valor predeterminado de la columna |
| {data.choose} | Elegir de una lista, para claves foráneas, enumeraciones y booleanos |
| {data.sql} | Escribir una expresión SQL, como `now()` |
| {data.clone} | Clonar la fila |
| {data.delete} | Eliminar las filas seleccionadas |
| {=secondary-z} | Deshacer el último cambio |

Con el menú contextual puede generar un UUID, guardar una celda en un archivo o cargarla desde un archivo.

## Pegar desde una hoja de cálculo

Copie las celdas en Excel o en otro programa y pulse {=secondary-v}. ripgrip rellena las celdas a partir de la seleccionada y agrega filas
nuevas si no hay suficientes.

## Enviar cambios
key: run

Haga clic en **Previsualizar cambios pendientes** para revisar el SQL. Para enviar los cambios, haga clic en la flecha verde o pulse
{run}. ripgrip los envía todos en una sola transacción.

![Las sentencias de los cambios anteriores](edit-preview)

Si otra persona ha modificado la misma celda después de que usted la cargara, ripgrip pregunta qué valor desea conservar.

![Una celda con dos valores nuevos](edit-newer)

**Revertir cambios** descarta todos los cambios sin enviar.

## Limitaciones

No puede editar:

- las vistas y los resultados que leen de varias tablas
- los resultados que no contienen la clave primaria de la tabla
- las columnas calculadas

Puede editar una tabla sin clave primaria siempre que ripgrip pueda distinguir sus filas.
