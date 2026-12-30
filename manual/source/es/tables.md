# Tablas

Para ver los datos de una tabla, haga doble clic en ella en el explorador. De forma predeterminada, se muestran 500 filas por página.

## Filtrar y ordenar

Para ver solo determinadas filas, introduzca una condición SQL como `status = 'paid'` en el campo `WHERE`. A medida que escribe, se sugieren nombres de columnas y de funciones. Haga clic en el botón del reloj para ver las 20 últimas condiciones que ha usado en la tabla.

![El campo WHERE con sugerencias](table-filter)

Haga clic en el nombre de una columna para ordenar las filas en orden ascendente. Haga clic otra vez para ordenarlas en orden descendente, y una tercera vez para quitar la ordenación. Para ordenar por varias columnas, mantenga pulsada la tecla {=shift} y haga clic en la columna siguiente.

También puede filtrar sin escribir una condición:

- Para ver solo las filas con el mismo valor, haga clic con el botón derecho en una celda y seleccione **Filtrar por**.
- Para seleccionar valores de una lista, haga clic con el botón derecho en el nombre de una columna y seleccione **Filtrar…**.

![Los valores de una columna con el número de filas](table-values)

Los resultados de las consultas también tienen un campo de filtro. Este filtro solo se aplica a las filas que ya están cargadas.

## Páginas

Para ir a otra página, haga clic en las flechas de la parte superior izquierda. Haga clic en el número de filas para contar todas las filas de la tabla, ir a la última página o cambiar el número de filas por página. Para cambiarlo en todas las tablas, vaya a **Configuración** > **Datos**.

## Seguir claves foráneas
key: data.follow data.peek

Puede ver la fila a la que hace referencia una clave foránea.

- Pulse {data.peek} para mostrar la fila debajo de la celda.
- Pulse {data.follow} para abrir la fila en la tabla a la que pertenece.

Esto también funciona en sentido contrario. Por ejemplo, puede ver los pedidos de un cliente desde la fila del cliente.

![El cliente de un pedido, debajo de la celda](table-peek)

Si la base de datos no tiene claves foráneas, puede agregar claves foráneas virtuales. En el explorador, haga clic con el botón derecho en la tabla y seleccione **Agregar clave foránea virtual…**. Las claves foráneas virtuales se guardan solo en ripgrip. También se usan en las sugerencias del editor y en los diagramas.

## Columnas y vistas virtuales
where: Clic derecho en una tabla > Agregar columna virtual

Puede agregar una columna cuyos valores se calculan con una expresión SQL, como `price * amount`.

Para guardar una consulta como vista, haga clic con el botón derecho en un esquema y seleccione **Agregar vista virtual…**. Las columnas y las vistas virtuales solo se guardan en ripgrip.

## Panel de valor y vista de registro

Haga clic en los botones de la parte superior derecha para abrir los siguientes paneles:

- **Mostrar panel de valor** abre un panel con el valor completo de la celda seleccionada. El contenido JSON se muestra con formato y las imágenes se visualizan como tales.
- **Mostrar registro** abre un panel con las columnas de la fila seleccionada, una debajo de otra.

![El registro de la segunda fila](table-record)

Para intercambiar las filas y las columnas de toda la tabla, seleccione **Transponer**.

## Columnas

Puede cambiar la forma en que se muestran las columnas. Los cambios se guardan para cada tabla.

- Para cambiar el orden, arrastre el nombre de una columna.
- Para cambiar el ancho, arrastre el borde de la columna. Haga doble clic en el borde para ajustar el ancho al contenido.
- Para anclar u ocultar una columna, haga clic con el botón derecho en su nombre.
- Para buscar columnas en una tabla ancha, o para mostrar, ocultar y mover varias, pulse {data.columns}. También puede copiar los nombres y los tipos de las columnas.

## Colores de fila

Puede resaltar las filas que contienen un valor determinado. Haga clic con el botón derecho en una celda y seleccione **Color de fila** para aplicar un color a todas las filas con el mismo valor.

![Pedidos con un color para cada estado y cuatro celdas seleccionadas](table-colors)

Para colorear los números según su magnitud, haga clic en el botón del ojo y seleccione **Colorear números según su valor**.

## Totales

Si selecciona varias celdas, en la barra de herramientas se muestran el número de celdas, la suma, el promedio, el mínimo y el máximo.

## Recargar
key: reload

Para recargar una tabla a intervalos regulares, haga clic en el botón del ojo y seleccione un intervalo en **Actualizar automáticamente**. La tabla no se recarga mientras contenga cambios sin enviar.
