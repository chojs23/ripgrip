# MongoDB

## Colecciones

Las colecciones se muestran como tablas. En los dos campos de la parte superior puede introducir una condición y un orden, con la sintaxis de `find` y `sort`.

Puede editar celdas, y agregar y quitar campos. Los cambios se envían del mismo modo que en las [tablas](editing). Los objetos y los arrays se abren en el panel de valor.

![Una colección con un filtro y un orden](mongodb)

: En MongoDB, las transacciones solo están disponibles en los replica sets. En los demás servidores, los cambios se guardan uno por uno.

## Consola

En una consola puede ejecutar comandos del shell de Mongo como los siguientes:

- `db.orders.find({status: "new"}).sort({total: -1})`
- `show collections`
- `use store`

No se admiten variables ni bucles de JavaScript.

![Una agregación y su resultado](mongodb-console)

## Conjuntos de réplicas e inicio de sesión

Para conectarse a un conjunto de réplicas, introduzca sus servidores en **Host**, separados por comas. Los datos se leen del servidor primario. Para leer de otro servidor, selecciónelo en **Leer de**.

En lugar de una contraseña, puede seleccionar un certificado de cliente, LDAP, Kerberos, AWS IAM o el inicio de sesión en el navegador (OIDC) en **Inicio de sesión**.

## Importar y exportar

Los archivos JSON usan el mismo formato que `mongoexport`, por lo que se conservan los tipos de las fechas y de los ID.
