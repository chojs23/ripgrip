# Tablas

Para abrir una tabla, haga doble clic en ella en el explorador. Cada página muestra 500 filas.

## Filtrar y ordenar

Escriba una condición SQL en el campo `WHERE`. ripgrip sugiere nombres de columnas y de funciones. El botón del reloj muestra las 20
últimas condiciones usadas en la tabla.

![El campo WHERE con sugerencias](table-filter)

Haga clic en el nombre de una columna para ordenar por ella, y otra vez para invertir el orden. Para ordenar por varias columnas, mantenga
pulsada la tecla {=shift} y haga clic en la columna siguiente.

También puede filtrar con el menú contextual:

- Para mostrar solo las filas con el mismo valor, haga clic con el botón derecho en una celda y elija **Filtrar por**.
- Para elegir valores de una lista, haga clic con el botón derecho en el nombre de una columna y elija **Filtrar…**.

![Los valores de una columna con el número de filas](table-values)

Los resultados de las consultas también tienen un campo de filtro, que busca solo en las filas cargadas.

## Páginas

Use las flechas de la parte superior izquierda para cambiar de página. Haga clic en el número de filas para contarlas todas. En
**Configuración** > **Datos** puede cambiar el número de filas por página.

## Seguir claves foráneas
key: data.follow data.peek

{data.peek} abre debajo de la celda la fila a la que hace referencia una clave foránea. {data.follow} abre esa fila en su tabla. Ambos
atajos funcionan también en sentido contrario, por ejemplo de un cliente a sus pedidos.

![El cliente de un pedido, debajo de la celda](table-peek)

Si la base de datos no tiene claves foráneas, haga clic con el botón derecho en la tabla del explorador y elija **Agregar clave foránea
virtual…**. Las claves foráneas virtuales existen solo en ripgrip y no modifican la base de datos. Las sugerencias del editor y los
diagramas también las usan.

## Panel de valor y vista de registro

Con los botones de la parte superior derecha puede abrir dos paneles. **Mostrar panel de valor** presenta el valor completo de la celda
seleccionada, da formato al JSON y muestra las imágenes. **Mostrar registro** presenta las columnas de la fila seleccionada una debajo de
otra.

![El registro de la segunda fila](table-record)

**Transponer** intercambia las filas y las columnas de la tabla.

## Columnas

Arrastre el nombre de una columna para moverla, o su borde para cambiar el ancho. Si hace doble clic en el borde, el ancho se ajusta al
contenido. Para anclar u ocultar una columna, haga clic con el botón derecho en su nombre. ripgrip guarda esta configuración para cada
tabla.

## Colores de fila

Haga clic con el botón derecho en una celda y elija **Color de fila** para colorear todas las filas que tienen el mismo valor.

![Pedidos con un color para cada estado y cuatro celdas seleccionadas](table-colors)

Para colorear los números según su magnitud, haga clic en el botón del ojo y elija **Colorear números según su valor**.

## Totales

Seleccione varias celdas para ver en la barra de herramientas el número de celdas, la suma, el promedio, el mínimo y el máximo.

## Recargar
key: reload

Para recargar la tabla a intervalos regulares, haga clic en el botón del ojo y elija el intervalo en **Actualizar automáticamente**.
ripgrip no recarga la tabla mientras contenga cambios sin enviar.
