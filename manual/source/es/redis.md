# Redis

## Explorar claves

Haga doble clic en una base de datos del explorador para ver sus claves. ripgrip agrupa las claves según los dos puntos de sus nombres, de
modo que `user:ada` está en la carpeta `user`. Puede filtrarlas con un patrón, como `user:*`, y por tipo.

![Claves que empiezan por user y los campos de una de ellas](redis)

ripgrip lee las claves en pasos pequeños con `SCAN` para no bloquear el servidor.

## Editar claves

Con los botones situados encima de la lista puede crear una clave, cambiar su expiración o eliminarla. Para renombrar o duplicar una
clave, haga clic en ella con el botón derecho. Escriba la expiración en el formato `90s`, `15m`, `2h` o `7d`.

Puede editar los campos de un hash, los miembros de un set y los elementos de una lista [como las filas de una tabla](editing).

: No puede editar cadenas de más de 1 MiB. En un stream puede agregar y eliminar entradas, pero no modificarlas.

## Streams y canales

En los streams, ripgrip muestra también los grupos de consumidores. Puede crear grupos, cambiar su posición, y confirmar entradas
pendientes o transferirlas a otro consumidor.

Para suscribirse a canales y enviar mensajes, haga clic con el botón derecho en el origen de datos y elija **Mostrar canales**.

## Análisis de memoria
where: Clic derecho en una base de datos > Analizar memoria

El análisis muestra las claves más grandes y el uso de memoria por patrón de nombre, tipo y expiración. En la imagen, la clave `jobs` ocupa el
70 % de la memoria.

![La memoria por patrón de nombre](redis-memory)

: El resultado es una estimación basada en un máximo de 100 000 claves. Haga clic en **Leer todas las claves** para incluir las restantes.
