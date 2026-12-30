# Redis

## Explorar claves

Haga doble clic en una base de datos en el explorador para ver sus claves. Las claves se agrupan en carpetas según los dos puntos de sus nombres. Por ejemplo, `user:ada` se muestra en la carpeta `user`. Puede filtrar las claves por tipo y con un patrón como `user:*`.

![Claves que empiezan por user y los campos de una de ellas](redis)

Las claves se leen con el comando `SCAN`.

## Editar claves

Con los botones situados encima de la lista puede agregar y eliminar claves, y cambiar su expiración. Introduzca la expiración con el formato `90s`, `15m`, `2h` o `7d`. Para renombrar o copiar una clave, haga clic en ella con el botón derecho.

Los campos de un hash, los miembros de un set y los elementos de una lista se editan del mismo modo que las [filas de una tabla](editing).

: Las cadenas de más de 1 MiB no se pueden editar. Las entradas de un stream se pueden agregar y eliminar, pero no modificar.

## Redis Cluster

Para conectarse a un Redis Cluster, introduzca la dirección de uno de sus servidores. Los demás servidores se detectan automáticamente.

: Los comandos con varias claves, como `DEL` y `MSET`, se dividen si las claves están en servidores distintos. En ese caso no son atómicos.

## Streams y canales

Al abrir un stream, también se muestran sus grupos de consumidores. Puede crear grupos de consumidores y cambiar su posición. Las entradas pendientes se pueden confirmar o asignar a otro consumidor.

Para suscribirse a canales o enviar mensajes, haga clic con el botón derecho en el origen de datos y seleccione **Mostrar canales**.

## Análisis de memoria
where: Clic derecho en una base de datos > Analizar memoria

Puede averiguar qué claves usan más memoria. Se muestran las claves más grandes y el uso de memoria por patrón de nombre, tipo y expiración.

![La memoria por patrón de nombre](redis-memory)

: El resultado es una estimación basada en un máximo de 100 000 claves. Para incluir las claves restantes, haga clic en **Leer todas las claves**.
