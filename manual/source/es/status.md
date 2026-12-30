# Estado del servidor

## Vista general
where: Clic derecho en un origen de datos > Mostrar estado

ripgrip actualiza el estado cada 5 segundos. Para desactivar la actualización, haga clic en el botón del reloj.

![El estado de un servidor PostgreSQL](status)

| Base de datos | Contenido |
| --- | --- |
| PostgreSQL, CockroachDB, Redshift, MySQL, MariaDB, SQL Server | Sesiones, bloqueos, sentencias más lentas |
| Redis | Memoria, clientes, comandos lentos |
| MongoDB | Operaciones en curso |
| SQLite | Tamaño del archivo y configuración |
| DynamoDB | Tablas, índices y capacidad |

## Detener una consulta o una sesión

Seleccione la sesión. El primer botón de la derecha detiene la consulta, y el segundo cierra la conexión. ripgrip muestra la sesión y pide
confirmación antes de detenerla.

: Con un origen de datos de solo lectura no puede detener consultas ni sesiones. En SQL Server solo puede cerrar la conexión.

## Bloqueos

La lista muestra las sesiones que esperan un bloqueo y las sesiones que lo mantienen. En la imagen, la segunda sesión espera a la primera, y
la tercera espera a la segunda.

![Las sesiones que esperan y las que bloquean](locks)
