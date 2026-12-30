# MongoDB

## Colecciones

Las colecciones se abren como tablas. Escriba un filtro y un orden en los dos campos situados encima, con la sintaxis de `find` y `sort`.
Puede editar celdas, agregar y quitar campos y enviar los cambios como en una [tabla](editing). El panel de valor muestra los objetos y
los arrays.

![Una colección con un filtro y un orden](mongodb)

: MongoDB solo admite transacciones en replica sets. En los demás servidores, ripgrip guarda los cambios uno por uno.

## Consola

Puede ejecutar llamadas del shell de Mongo, como `db.orders.find({status: "new"}).sort({total: -1})`, y comandos como `show collections` y
`use store`. ripgrip no admite variables ni bucles de JavaScript.

![Una agregación y su resultado](mongodb-console)

## Importar y exportar

Los archivos JSON usan el formato de `mongoexport`, por lo que las fechas y los ids conservan su tipo.
