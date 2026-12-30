# Comparar

## Comparar estructuras
where: Clic derecho en un esquema > Comparar estructura

Elija qué esquema desea modificar. El SQL de la parte inferior contiene los cambios de todas las diferencias marcadas. Al principio,
ripgrip deja sin marcar las diferencias que eliminarían datos.

![Los cambios para que staging coincida con shop](compare-structure)

Haga clic en **Aplicar…** para ejecutar el SQL, o en **Abrir en consola** para editarlo antes.

: Los dos esquemas deben ser del mismo tipo de base de datos. ripgrip no compara el orden de las columnas.

## Comparar datos
where: Clic derecho en una tabla > Comparar datos

ripgrip empareja las filas por la clave primaria. Las filas nuevas aparecen en verde y las eliminadas, en gris. Las celdas modificadas
muestran los dos valores. Puede previsualizar el SQL y enviarlo igual que al [editar datos](editing#submit).

![Las filas que difieren, con los valores anteriores y los nuevos](compare-data)

Para comparar solo una parte de las filas, escriba una condición. La lista muestra hasta 10 000 diferencias.

## Comparar resultados
where: Clic derecho en la pestaña de un resultado > Comparar con

Este comando compara las filas cargadas de dos resultados, que pueden proceder de orígenes de datos distintos.

## Comparar textos
menu: Editar > Comparar con

Puede comparar una consola o un archivo con otra consola, con otro archivo o con el portapapeles. Haga clic en una flecha para copiar una
línea al otro lado.

![Una consola y el portapapeles](compare-texts)
