# MongoDB
Las colecciones se ven como tablas, y la consola acepta las llamadas del shell de Mongo.

## Colecciones

Los campos encima de los documentos son los de `find` y `sort`, con la misma sintaxis. Se pueden editar celdas, agregar y quitar campos, y enviar los
cambios como en una [tabla](editing). Una celda con un objeto o una lista se abre en el panel de valor.

![Una colección con un filtro y un orden](mongodb)

: Sin un replica set, MongoDB no tiene transacciones. Los cambios se guardan entonces uno tras otro.

## Consola

Una cadena de llamadas a la vez, como `db.orders.find({status: "new"}).sort({total: -1})`. También `show collections`, `use store` y los demás
comandos habituales. No es una consola de JavaScript, así que no hay variables ni bucles.

![Una agregación y su resultado](mongodb-console)

## Importar y exportar

Los archivos JSON se escriben como los de `mongoexport`, así que las fechas y los ids conservan su tipo.
