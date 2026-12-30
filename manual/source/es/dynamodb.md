# DynamoDB

## Conectarse

Elija un perfil de AWS y una región, o indique una clave de acceso. Para DynamoDB Local, escriba el endpoint `http://localhost:8000`.

## Elementos

Los elementos se editan como las filas de una [tabla](editing). Para agregar un atributo, haga clic en **Nuevo atributo…**. Para quitar un
atributo, vacíe su celda.

: Se pueden enviar hasta 100 elementos a la vez. Los atributos de la clave no se pueden modificar.

## Consola

La consola usa PartiQL.

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

Si la condición no incluye la clave de la tabla o de un índice, DynamoDB lee la tabla completa. AWS cobra por todos los datos leídos.

El tamaño, los índices y la capacidad de las tablas se muestran en el [estado del servidor](status).
