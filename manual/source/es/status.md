# Estado del servidor
Qué hace el servidor en este momento, quién está conectado y quién espera a quién.

## Resumen
where: Clic derecho en un origen de datos > Mostrar estado

Los números y la lista de abajo se recargan cada 5 segundos. El botón con el reloj lo desactiva.

![El estado de un servidor PostgreSQL](status)

| Base de datos | Qué se ve |
| --- | --- |
| PostgreSQL, MySQL y similares, SQL Server | Sesiones, bloqueos, sentencias más lentas |
| Redis | Memoria, clientes, comandos lentos |
| MongoDB | Operaciones en curso |
| SQLite | Tamaño y configuración del archivo |
| DynamoDB | Tablas, índices y su capacidad |

## Detener una consulta

Seleccione una sesión. El primer botón de la derecha detiene su consulta; el segundo cierra la conexión entera. ripgrip muestra de quién es la
sesión y pregunta antes.

: No funciona en un origen de datos de solo lectura. SQL Server solo puede cerrar la conexión.

## Bloqueos

Cada línea es una sesión que espera, o a la que otras esperan. En la imagen, la segunda sesión espera a la primera, y la tercera, a la segunda. La que hay que
mirar es, por tanto, la primera.

![Quién espera a quién](locks)
