# Editar datos

Los cambios se guardan en la base de datos al enviarlos.

![Una fila modificada, una eliminada y una nueva](edit-pending)

Las celdas modificadas se muestran en azul, las filas eliminadas en gris y las filas nuevas en verde.

## Editar celdas

Haga doble clic en una celda, o selecciónela y pulse {=enter}. Para pasar a la celda siguiente, pulse {=tab}. Si selecciona varias celdas
y escribe un valor, este se introduce en todas ellas.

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

Copie las celdas en Excel o en otro programa y pulse {=secondary-v}. Los valores se pegan a partir de la celda seleccionada. Si no hay
filas suficientes, se agregan filas nuevas.

## Enviar cambios
key: run

Para revisar el SQL, haga clic en **Previsualizar cambios pendientes**. Para enviar los cambios, haga clic en la flecha verde o pulse
{run}. Todos los cambios se envían en una sola transacción.

![Las sentencias de los cambios anteriores](edit-preview)

Si otra persona ha modificado la misma celda después de que usted la cargara, ripgrip pregunta qué valor desea conservar.

![Una celda con dos valores nuevos](edit-newer)

**Revertir cambios** descarta todos los cambios que no se han enviado.

## Limitaciones

No se pueden editar:

- las vistas y los resultados que leen de varias tablas
- los resultados que no contienen la clave primaria de la tabla
- las columnas calculadas

Una tabla sin clave primaria se puede editar si ripgrip puede distinguir sus filas.
