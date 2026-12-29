# Explorador
El panel **Bases de datos**, a la izquierda, contiene todas las bases con sus tablas, columnas, claves, índices y rutinas.

![Una tabla con sus columnas en el explorador](explorer)

## Abrir objetos
key: explorer

Haga doble clic en una tabla para ver sus datos, o pulse {=enter}. {=shift-enter} la abre junto a la pestaña actual. {explorer.ddl}
muestra el SQL que la crea.

Lo demás está en el menú del clic derecho, que también indica los atajos.

![El menú contextual de una tabla](table-menu)

**Nueva sentencia** empieza un `SELECT`, `INSERT` o `UPDATE` con todas las columnas incluidas. También se pueden arrastrar tablas y
columnas a una consola. Si hay varias seleccionadas, llegan como lista.

## Filtrar
key: explorer.filter

{explorer.filter} lleva al filtro. El árbol muestra entonces solo lo que coincide, con las letras encontradas resaltadas.

![El filtro con el texto cust](explorer-filter)

También basta con empezar a escribir cuando el árbol tiene el foco. En ese caso solo se salta a la siguiente línea que coincide.

## Elegir bases de datos y esquemas
where: Clic derecho > Elegir esquemas

Junto a cada base de datos se indica cuántos de sus esquemas se muestran, por ejemplo “3 de 6”. Un clic ahí abre la lista. Los esquemas
del propio sistema, como `pg_catalog`, `mysql` o `sys`, también están, pero sin marcar.

![La lista de esquemas de una base de datos](schemas)

Lo que se oculta aquí tampoco aparece en [Ir a](search#go-to). Las sugerencias del editor lo siguen conociendo.

## Opciones de vista

El ojo de la parte superior cambia el aspecto del árbol: carpetas para tablas y columnas, carpetas vacías, tipos y comentarios, y orden
de las columnas por nombre.

## Actualizar
key: reload

ripgrip lee la estructura una vez y tiene en cuenta sus propios cambios. Si otra persona ha cambiado algo, pulse {reload} con el foco en
el explorador.
