# Comparar
Encuentra las diferencias entre dos esquemas, tablas, resultados o textos, y escribe el SQL que las elimina.

## Estructura
where: Clic derecho en un esquema > Comparar estructura

Elija qué lado cambia. Cada diferencia tiene una casilla, y el SQL de abajo contiene las marcadas. Las que eliminarían datos no están marcadas
al principio.

![Los cambios para que staging quede igual que shop](compare-structure)

**Aplicar…** lo ejecuta, y **Abrir en consola** permite cambiarlo antes.

: Ambos esquemas tienen que ser del mismo tipo de base de datos. El orden de las columnas no se tiene en cuenta.

## Datos
where: Clic derecho en una tabla > Comparar datos

Las filas se emparejan por la clave primaria. Las nuevas son verdes, las eliminadas grises, y las celdas modificadas muestran los dos valores.
Como al [editar](editing#submit), se puede ver el SQL antes de enviarlo.

![Las filas que difieren, con los valores anteriores y nuevos](compare-data)

Una condición limita la comparación a las filas que interesan. Se listan hasta 10 000 diferencias.

## Resultados
where: Clic derecho en la pestaña de un resultado > Comparar con

Compara las filas cargadas de dos consultas, también de orígenes de datos distintos.

## Textos
menu: Editar > Comparar con

Compara una consola o un archivo con otro, o con el portapapeles. Las flechas pasan líneas sueltas de un lado al otro.

![Una consola y el portapapeles](compare-texts)
