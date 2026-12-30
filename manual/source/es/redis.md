# Redis

## Explorar claves

Haga doble clic en una base de datos del explorador para ver sus claves. Las claves se agrupan según los dos puntos que contienen sus
nombres, de modo que `user:ada` está en la carpeta `user`. Las claves se pueden filtrar con un patrón, como `user:*`, y por tipo.

![Claves que empiezan por user y los campos de una de ellas](redis)

ripgrip lee las claves en pasos pequeños con `SCAN` para no bloquear el servidor.

## Editar claves

Con los botones situados encima de la lista puede crear una clave, cambiar su expiración o eliminarla. Para renombrar o duplicar una clave,
haga clic en ella con el botón derecho. La expiración se escribe en el formato `90s`, `15m`, `2h` o `7d`.

Los campos de un hash, los miembros de un set y los elementos de una lista se editan [como las filas de una tabla](editing).

: Las cadenas de más de 1 MiB no se pueden editar. Las entradas de un stream se pueden agregar y eliminar, pero no modificar.

## Streams y canales

Para los streams, ripgrip muestra también los grupos de consumidores. Puede crear grupos, cambiar su posición, y confirmar entradas pendientes o
transferirlas a otro consumidor.

Para suscribirse a canales y enviar mensajes, haga clic con el botón derecho en el origen de datos y elija **Mostrar canales**.

## Análisis de memoria
where: Clic derecho en una base de datos > Analizar memoria

El análisis muestra las claves más grandes y el uso de memoria por patrón de nombre, tipo y expiración. En la imagen, la clave `jobs` ocupa el
70 % de la memoria.

![La memoria por patrón de nombre](redis-memory)

: El resultado es una estimación basada en un máximo de 100 000 claves. Haga clic en **Leer todas las claves** para incluir las restantes.
