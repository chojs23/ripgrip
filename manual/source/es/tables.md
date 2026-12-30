# Tablas

Para abrir una tabla, haga doble clic en ella en el explorador. Cada página muestra 500 filas.

## Filtrar y ordenar

Escriba una condición SQL en el campo `WHERE`. ripgrip sugiere nombres de columnas y de funciones. El botón del reloj muestra las 20
últimas condiciones usadas en la tabla.

![El campo WHERE con sugerencias](table-filter)

Haga clic en el nombre de una columna para ordenar por ella. Con otro clic se invierte el orden. Para ordenar por varias columnas,
mantenga pulsada la tecla {=shift} y haga clic en la columna siguiente.

También puede filtrar con el menú contextual:

- Para mostrar solo las filas con el mismo valor, haga clic con el botón derecho en una celda y elija **Filtrar por**.
- Para elegir valores de una lista, haga clic con el botón derecho en el nombre de una columna y elija **Filtrar…**.

![Los valores de una columna con el número de filas](table-values)

Los resultados de las consultas también tienen un campo de filtro, que busca solo en las filas cargadas.

## Páginas

Para cambiar de página, use las flechas de la parte superior izquierda. Para contar todas las filas, haga clic en el número de filas. El
número de filas por página se puede cambiar en **Configuración** > **Datos**.

## Seguir claves foráneas
key: data.follow data.peek

{data.peek} muestra debajo de la celda la fila a la que hace referencia una clave foránea. {data.follow} abre esa fila en su tabla.
Ambos comandos funcionan también en sentido contrario, por ejemplo de un cliente a sus pedidos.

![El cliente de un pedido, debajo de la celda](table-peek)

Si la base de datos no tiene claves foráneas, haga clic con el botón derecho en la tabla del explorador y elija **Agregar clave foránea
virtual…**. Las claves foráneas virtuales se guardan solo en ripgrip. Las sugerencias del editor y los diagramas también las usan.

## Panel de valor y vista de registro

Con los botones de la parte superior derecha se abren dos paneles. **Mostrar panel de valor** presenta el valor completo de la celda
seleccionada, con formato si es JSON y como imagen si contiene una. **Mostrar registro** presenta la fila seleccionada en vertical.

![El registro de la segunda fila](table-record)

**Transponer** intercambia las filas y las columnas de la tabla.

## Columnas

Para mover una columna, arrastre su nombre. Para cambiar el ancho, arrastre el borde de la columna. Si hace doble clic en el borde, el
ancho se ajusta al contenido. Para anclar u ocultar una columna, haga clic con el botón derecho en su nombre. Esta configuración se
guarda para cada tabla.

## Colores de fila

Haga clic con el botón derecho en una celda y elija **Color de fila** para colorear todas las filas que tienen el mismo valor.

![Pedidos con un color para cada estado y cuatro celdas seleccionadas](table-colors)

Para colorear los números según su magnitud, haga clic en el botón del ojo y elija **Colorear números según su valor**.

## Totales

Al seleccionar varias celdas, la barra de herramientas muestra el número de celdas, la suma, el promedio, el mínimo y el máximo.

## Recargar
key: reload

Para recargar la tabla periódicamente, haga clic en el botón del ojo y elija un intervalo en **Actualizar automáticamente**. La tabla no se
recarga mientras contenga cambios sin enviar.
