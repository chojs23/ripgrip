# Buscar
Cuatro búsquedas, según lo que se sepa.

## Por nombre
menu: Navegar > Ir a
key: go-to

{go-to} busca tablas, columnas, consolas, archivos recientes, comandos y ajustes. Basta con una parte del nombre.

![Tablas y columnas con cust en el nombre](go-to)

## Un comando
menu: Ayuda > Buscar comando
key: commands

Aquí están todos los comandos de ripgrip, también los que no tienen atajo ni botón.

## En archivos y consolas
menu: Editar > Buscar en archivos
key: find-in-files

Busca en las consolas y en las carpetas del panel **Archivos**, con expresiones regulares si hace falta. {replace-in-files} reemplaza. Antes se ven
todos los lugares, y se pueden excluir algunos.

## En las filas de todas las tablas
menu: Editar > Buscar en los datos
key: find-in-data

Para cuando se tiene un valor y no se sabe dónde está guardado.

![Tres productos con la palabra lamp](find-in-data)

ripgrip consulta cada tabla una sola vez. El tiempo y el número de filas por tabla están limitados, para que una tabla grande no detenga la búsqueda.

: Para bases de datos SQL. Las columnas binarias se omiten.

## Volver atrás
key: back forward

{back} vuelve al lugar anterior, y {last-edit}, a la última edición.

## Marcadores
menu: Navegar > Alternar marcador
key: bookmark

Marca una línea o una pestaña. El panel **Marcadores** los lista, con una nota si se agrega.
