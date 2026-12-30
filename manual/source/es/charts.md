# Gráficos, mapas y resumen de columnas

## Gráfico
where: Botón con barras, encima de una tabla o un resultado

Elija las columnas para X e Y. Las filas con el mismo valor de X se combinan mediante la suma, el promedio o el recuento. Las fechas se
pueden agrupar por día, semana, mes o año. Si elige una columna en **Separar por**, el gráfico muestra una línea para cada uno de sus
valores.

![Pedidos con una línea para cada estado](chart)

Puede elegir entre barras, líneas y puntos. Para crear un histograma, elija **Rangos (histograma)** en X.

Con el botón de la derecha puede guardar el gráfico como PNG o SVG, o copiarlo al portapapeles.

: El gráfico muestra solo las filas cargadas. Tiene como máximo 8 líneas, y los demás valores se agrupan en “Otros”. En Linux no se puede
copiar el gráfico.

## Mapa
where: Botón con un mapa, encima de una tabla o un resultado

El botón se muestra si la tabla tiene una columna con ubicaciones. Se admiten geometrías de PostGIS y MySQL, GeoJSON y WKT, así como la
latitud y la longitud en dos columnas. Haga clic en un punto para seleccionar su fila.

![Nueve tiendas en el mapa](map)

El mapa muestra costas, fronteras y ciudades, pero no calles. Funciona sin conexión a internet.

## Resumen de la columna
where: Clic derecho en el nombre de una columna > Resumen de la columna

El resumen muestra el número de valores vacíos y de valores distintos, el mínimo, el máximo y la distribución. En las columnas de texto
muestra los valores más frecuentes. Haga clic en un valor para filtrar por él.

![El resumen de una columna con números](summary)

: En una tabla se leen hasta 1 000 000 de filas. Haga clic en **Leer todas las filas** para leer las restantes.
