# Tablas
Un doble clic en una tabla del explorador muestra sus filas, de 500 en 500.

## Filtrar y ordenar

Escriba una condición detrás de `WHERE`, como en SQL. El campo sugiere columnas y funciones, y el reloj guarda las 20 últimas condiciones de
esta tabla.

![El campo WHERE, con sugerencias](table-filter)

Un clic en el nombre de una columna ordena por ella, y otro clic invierte el orden. Con {=shift} se agrega una segunda columna.

Otras dos formas suelen ser más rápidas:

- Clic derecho en una celda y **Filtrar por**, para ver todas las filas con el mismo valor.
- Clic derecho en el nombre de una columna y **Filtrar…**, para ver la lista de sus valores.

![Los valores de una columna, con el número de filas](table-values)

Los resultados de consultas también tienen un campo para filtrar. Solo busca en las filas cargadas.

## Páginas

Las flechas de arriba a la izquierda pasan de página. Un clic en el número de filas las cuenta todas. Las filas por página se fijan en
**Configuración** > **Datos**.

## Seguir claves foráneas
key: data.follow data.peek

{data.peek} muestra la fila a la que apunta una clave foránea sin salir de la tabla. {data.follow} va hasta ella. Ambos funcionan también
en sentido contrario, de un cliente a sus pedidos.

![El cliente de un pedido, debajo de la celda](table-peek)

Si la base de datos no tiene claves foráneas, defina las suyas: clic derecho en la tabla del explorador y **Agregar clave foránea virtual…**.
Solo las conoce ripgrip, y las usan también las sugerencias y los diagramas.

## Valores largos y filas anchas

Los dos botones de arriba a la derecha abren un panel junto a la tabla. **Mostrar panel de valor** contiene el texto completo de una celda, con
el JSON repartido en líneas y las imágenes como imágenes. **Mostrar registro** presenta la fila de arriba abajo.

![El registro de la segunda fila](table-record)

**Transponer** cambia filas por columnas en toda la tabla.

## Columnas

Arrastre el nombre de una columna para moverla y su borde para cambiar el ancho; un doble clic en el borde lo ajusta al contenido. En el menú
contextual del nombre se puede anclar la columna a la izquierda u ocultarla. ripgrip lo recuerda para cada tabla.

## Colores

Haga clic derecho en una celda y elija **Color de fila** para colorear todas las filas con ese valor, por ejemplo cada estado.

![Pedidos con un color para cada estado, y cuatro celdas seleccionadas](table-colors)

**Colorear números según su valor**, en el menú del ojo, convierte los números en un mapa de calor.

## Totales

Al seleccionar varias celdas, la barra de herramientas muestra cuántas son, su suma y promedio, y los valores mínimo y máximo.

## Recargar
key: reload

**Actualizar automáticamente**, en el menú del ojo, recarga cada pocos segundos. Espera mientras haya cambios sin enviar.
