# Gráficos, mapas y resúmenes
Tres formas de ver qué hay en una tabla sin escribir una consulta.

## Gráfico
where: Botón con barras, encima de una tabla o un resultado

Elija las columnas para X e Y. Las filas con la misma X se combinan por suma, promedio o cantidad, y las fechas por día, semana, mes o año.
**Separar por** dibuja una línea para cada valor de otra columna.

![Pedidos como una línea para cada estado](chart)

Hay barras, líneas y puntos. Para un histograma, elija **Rangos (histograma)** en X.

El botón de la derecha guarda el gráfico como PNG o SVG, o lo copia para un correo o un documento.

: El gráfico muestra las filas cargadas, no toda la tabla. Admite hasta 8 líneas, y el resto se agrupa en “Otros”. En Linux no se puede
copiar.

## Mapa
where: Botón con un mapa, encima de una tabla o un resultado

El botón aparece si la tabla contiene ubicaciones: geometrías de PostGIS o MySQL, GeoJSON, WKT, o dos columnas con latitud y longitud. Un clic en
un punto selecciona su fila.

![Nueve tiendas en el mapa](map)

El mapa tiene costas, fronteras y ciudades, pero no calles. Forma parte de ripgrip, así que no se descarga nada de internet.

## Resumen de la columna
where: Clic derecho en el nombre de una columna > Resumen de la columna

Cuántos valores faltan, cuántos son distintos, el mínimo, el máximo y cómo se reparten. En las columnas de texto figuran los valores más
frecuentes. Un clic en uno filtra por él.

![El resumen de una columna con números](summary)

: En una tabla, el servidor lee hasta 1 000 000 de filas. **Leer todas las filas** lee el resto.
