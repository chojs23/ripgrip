# Buscar

## Tablas, consolas y archivos
menu: Navegar > Ir a
key: go-to

{go-to} busca tablas, columnas, consolas, archivos recientes, comandos y ajustes por una parte del nombre.

![Tablas y columnas con cust en el nombre](go-to)

## Comandos
menu: Ayuda > Buscar comando
key: commands

La lista contiene todos los comandos de ripgrip, incluidos los que no tienen atajo ni botón.

## Texto en archivos
menu: Editar > Buscar en archivos
key: find-in-files

La búsqueda abarca las consolas y las carpetas del panel **Archivos**. Puede usar expresiones regulares. {replace-in-files} abre la misma
ventana para reemplazar texto. ripgrip muestra antes todas las coincidencias, y usted puede excluir las que no desee reemplazar.

## Valores en tablas
menu: Editar > Buscar en los datos
key: find-in-data

Este comando busca un valor en las filas de todas las tablas.

![Tres productos con la palabra lamp](find-in-data)

ripgrip ejecuta una consulta para cada tabla. Limita el tiempo y el número de filas por tabla, por lo que puede omitir coincidencias en
tablas grandes.

: La búsqueda funciona solo con bases de datos SQL y omite las columnas binarias.

## Ir atrás y adelante
key: back forward

{back} vuelve a la posición anterior y {forward} avanza a la siguiente. {last-edit} va a la posición de la última edición.

## Marcadores
menu: Navegar > Alternar marcador
key: bookmark

Puede poner un marcador en una línea o en una pestaña. Los encontrará en el panel **Marcadores**, donde puede agregarles notas.
