# DynamoDB
Tablas y elementos, con PartiQL en la consola.

## Conectar

Elija el perfil de la configuración de AWS y la región, o indique una clave de acceso. Para DynamoDB Local, el endpoint es `http://localhost:8000`.

## Elementos

Los elementos se editan como las filas de una [tabla](editing). **Nuevo atributo…** agrega un atributo, y vaciar una celda lo quita.

: Se envían hasta 100 elementos a la vez. Los atributos de la clave no se pueden cambiar.

## Consola

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

Si la condición no contiene la clave de la tabla o de un índice, DynamoDB lee la tabla entera, y esa lectura se cobra.

El [estado](status) muestra las tablas con su tamaño, índices y capacidad.
