# Redis
Las claves como árbol, con sus valores al lado.

## Explorar claves

Haga doble clic en una base de datos del explorador. Las carpetas salen de los dos puntos de los nombres, así que `user:ada` está en `user`. El
campo de arriba acepta un patrón como `user:*`, y la lista de al lado, un tipo.

![Claves que empiezan con user, y los campos de una](redis)

ripgrip lee los nombres en pasos pequeños con `SCAN`, y así no bloquea el servidor.

## Cambiar claves

Los botones encima de la lista crean una clave, cambian la expiración o eliminan claves. En el menú contextual también se puede renombrar y duplicar
una. La expiración se escribe `90s`, `15m`, `2h` o `7d`.

Los valores se editan [como filas](editing): campos de un hash, miembros de un set, elementos de una lista.

: Los textos de más de 1 MiB no se pueden editar. Las entradas de un stream se pueden agregar y eliminar, pero no cambiar.

## Streams y canales

Para un stream hay una lista de sus grupos de consumidores. Se pueden crear y mover grupos, y confirmar entradas pendientes o transferirlas a otro
consumidor.

**Mostrar canales**, en el menú del origen de datos, escucha canales y envía mensajes.

## Qué ocupa la memoria
where: Clic derecho en una base de datos > Analizar memoria

Las claves más grandes, y la memoria por patrón de nombre, tipo y expiración. En la imagen, una sola clave llamada `jobs` ocupa el 70 %.

![La memoria por patrón de nombre](redis-memory)

: Se miden las primeras 100 000 claves, una muestra suficiente. **Leer todas las claves** mide el resto.
