# DynamoDB

## Conectarse

Seleccione un perfil de AWS y una región, o introduzca una clave de acceso. Para conectarse a DynamoDB Local, introduzca `http://localhost:8000` como endpoint.

## Elementos

Los elementos se editan del mismo modo que las filas de una [tabla](editing). Para agregar un atributo, haga clic en **Nuevo atributo…**. Para quitar un atributo, vacíe su celda.

: Puede enviar hasta 100 elementos a la vez. Los atributos de clave no se pueden modificar.

## Consola

Las consultas de la consola se escriben en PartiQL.

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

Si la condición no incluye la clave de la tabla o de un índice, DynamoDB lee toda la tabla. En este caso, AWS cobra por todos los datos leídos.

Puede ver el tamaño, los índices y la capacidad de las tablas en el [estado del servidor](status).
