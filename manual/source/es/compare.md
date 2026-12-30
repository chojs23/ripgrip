# Comparar

## Comparar estructuras
where: Clic derecho en un esquema > Comparar estructura

Elija qué esquema desea modificar. El SQL de la parte inferior contiene los cambios de todas las diferencias marcadas. Las diferencias que
eliminarían datos no están marcadas de forma predeterminada.

![Los cambios para que staging coincida con shop](compare-structure)

Haga clic en **Aplicar…** para ejecutar el SQL, o en **Abrir en consola** para editarlo antes.

: Los dos esquemas deben ser del mismo tipo de base de datos. El orden de las columnas no se compara.

## Comparar datos
where: Clic derecho en una tabla > Comparar datos

Las filas se emparejan por la clave primaria. Las filas nuevas se muestran en verde y las eliminadas, en gris. Las celdas modificadas
muestran los dos valores. El SQL se puede previsualizar y enviar igual que al [editar datos](editing#submit).

![Las filas que difieren, con los valores anteriores y los nuevos](compare-data)

Para comparar solo una parte de las filas, escriba una condición. Se muestran hasta 10 000 diferencias.

## Comparar resultados
where: Clic derecho en la pestaña de un resultado > Comparar con

Este comando compara las filas cargadas de dos resultados. Los resultados pueden proceder de orígenes de datos distintos.

## Comparar textos
menu: Editar > Comparar con

Puede comparar una consola o un archivo con otra consola, con otro archivo o con el portapapeles. Haga clic en una flecha para copiar una
línea al otro lado.

![Una consola y el portapapeles](compare-texts)
