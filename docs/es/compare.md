# Comparar

## Comparar estructuras
where: Clic derecho en un esquema > Comparar estructura

Puede ver las diferencias entre dos esquemas y modificar uno de ellos para que coincida con el otro.

1. Seleccione el esquema que desea modificar.
2. Seleccione las diferencias que desea aplicar. Las diferencias que eliminarían datos no están seleccionadas de forma predeterminada.
3. Revise el SQL de la parte inferior y haga clic en **Aplicar…**. Si desea editar el SQL antes de ejecutarlo, haga clic en **Abrir en consola**.

![Los cambios para que staging coincida con shop](compare-structure)

Para comparar dos tablas, vistas o rutinas, seleccione ambas en el explorador, haga clic en ellas con el botón derecho y seleccione **Comparar estructura…**.

Si el esquema que se va a modificar consta de [archivos SQL](data-sources#sql-files), haga clic en **Actualizar archivos…** para escribir las diferencias en los archivos.

: Los dos esquemas deben pertenecer al mismo tipo de base de datos. El orden de las columnas no se compara.

## Comparar datos
where: Clic derecho en una tabla > Comparar datos

Puede comparar los datos de dos tablas. Se comparan entre sí las filas con el mismo valor de clave primaria. Las filas agregadas se muestran en verde y las eliminadas, en gris. Las celdas con valores distintos muestran ambos valores.

![Las filas que difieren, con los valores anteriores y los nuevos](compare-data)

Para aplicar las diferencias a una tabla, revise el SQL y envíelo del mismo modo que al [editar datos](editing#submit). Para comparar solo algunas de las filas, introduzca una condición. Se muestran hasta 10 000 diferencias.

## Comparar resultados
where: Clic derecho en la pestaña de un resultado > Comparar con

Puede comparar los resultados de dos consultas, aunque procedan de orígenes de datos distintos. Solo se comparan las filas cargadas.

## Cambios desde la última ejecución
menu: Ejecutar > Volver a ejecutar y mostrar cambios

Puede volver a ejecutar una consulta y ver qué filas han cambiado desde la última ejecución. Haga clic en **Volver a ejecutar y mostrar cambios** debajo del resultado.

![Las filas que han cambiado desde la última ejecución](query-changes)

Para volver al resultado, haga clic en **Volver a todas las filas**.

## Comparar textos
menu: Editar > Comparar con

Puede comparar el texto de una consola o de un archivo con otra consola, otro archivo o el portapapeles. Haga clic en una flecha para copiar la línea al otro lado.

![Una consola y el portapapeles](compare-texts)
