# Estado del servidor

## Vista general
where: Clic derecho en un origen de datos > Mostrar estado

Puede ver la actividad y el uso de un servidor. La información disponible depende de la base de datos.

![El estado de un servidor PostgreSQL](status)

| Base de datos | Contenido |
| --- | --- |
| PostgreSQL, CockroachDB, Redshift, MySQL, MariaDB, SQL Server | Sesiones, bloqueos, sentencias más lentas |
| Redis | Memoria, clientes, comandos lentos |
| MongoDB | Operaciones en curso |
| SQLite | Tamaño del archivo y configuración |
| DynamoDB | Tablas, índices y capacidad |

El estado se actualiza cada 5 segundos. Para desactivar la actualización automática, haga clic en el botón del reloj.

## Detener una consulta o una sesión

Puede detener una consulta en curso o cerrar la conexión de una sesión. Seleccione la sesión y haga clic en uno de los botones de la derecha. El primer botón detiene la consulta y el segundo cierra la conexión. Antes se muestra una ventana de confirmación con información sobre la sesión.

: Estos comandos no están disponibles para los orígenes de datos de solo lectura. En SQL Server solo se puede cerrar la conexión.

## Bloqueos

Puede comprobar si hay sesiones que esperan a otras sesiones. La lista contiene las sesiones que esperan un bloqueo y las sesiones que lo mantienen.

![Las sesiones que esperan y las que bloquean](locks)

En este ejemplo, la segunda sesión espera a la primera, y la tercera espera a la segunda.
