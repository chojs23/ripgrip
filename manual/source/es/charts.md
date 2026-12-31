# Gráficos, mapas y resumen de columnas

## Gráfico
where: Botón con barras, debajo de una tabla o un resultado

Puede mostrar una tabla o el resultado de una consulta como gráfico. Para crear el gráfico, seleccione las columnas de los ejes X e Y.

- Las filas con el mismo valor de X se pueden combinar mediante la suma, el promedio o el recuento.
- Las fechas se pueden agrupar por día, semana, mes o año.
- Si selecciona una columna en **Separar por**, se muestra una línea distinta para cada valor de la columna.

![Pedidos con una línea para cada estado](chart)

Puede elegir entre barras, líneas y puntos. Para crear un histograma, seleccione **Rangos (histograma)** en el eje X.

Haga clic en el botón de la derecha para guardar el gráfico como archivo PNG o SVG, o para copiarlo al portapapeles.

: Los gráficos solo incluyen las filas cargadas. Se muestran hasta 8 líneas, y los valores restantes se agrupan en “Otros”. En Linux, los gráficos no se pueden copiar al portapapeles.

## Mapa
where: Botón con un mapa, debajo de una tabla o un resultado

Las tablas y los resultados que contienen ubicaciones se pueden mostrar en un mapa. El botón del mapa solo está disponible para los siguientes tipos de ubicaciones:

- Geometrías de PostGIS y MySQL
- GeoJSON y WKT
- Columnas con latitud y longitud

Haga clic en un punto del mapa para seleccionar su fila.

![Nueve tiendas en el mapa](map)

El mapa muestra costas, fronteras y ciudades, pero no calles. Se puede usar sin conexión a internet.

## Resumen de la columna
where: Clic derecho en el nombre de una columna > Resumen de la columna

Puede ver un resumen de los valores de una columna. Este incluye el número de valores vacíos y de valores distintos, el mínimo, el máximo y la distribución. En las columnas de texto también se enumeran los valores más frecuentes. Haga clic en un valor para ver solo las filas que lo contienen.

![El resumen de una columna con números](summary)

: Se leen hasta 1 000 000 de filas de una tabla. Para incluir las filas restantes, haga clic en **Leer todas las filas**.
