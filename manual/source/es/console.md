# Consola de consultas

En una consola puede escribir y ejecutar SQL. Cada consola pertenece a un origen de datos. ripgrip guarda el texto automáticamente.

![Una consola después de tres sentencias, una de ellas con un error](console-ran)

## Ejecutar sentencias
menu: Ejecutar > Ejecutar o enviar
key: run

{run} ejecuta la sentencia en la que está el cursor o el texto seleccionado. La sentencia que se va a ejecutar tiene un marco verde.

Después de la ejecución, el estado aparece delante de la sentencia y el tiempo transcurrido, detrás. Si una sentencia falla, sitúe el
puntero sobre el icono de estado para leer el error. El estado y el tiempo desaparecen al editar la sentencia.

Si el cursor está en una subconsulta, ripgrip pregunta qué parte desea ejecutar.

![La elección entre la subconsulta y la sentencia completa](console-choose)

Para ejecutar siempre la misma parte, vaya a **Configuración** > **Editor SQL** y elija la sentencia completa, la consulta más interna,
todo a partir del cursor o el texto completo.

Para detener una consulta, haga clic en el botón cuadrado situado junto a la flecha verde.

## Resultados

El resultado de cada consulta se abre en una pestaña debajo de la consola. La pestaña lleva el nombre de la tabla. Para usar otro nombre,
escriba un comentario encima de la consulta.

```sql
-- Mejores clientes desde julio
> SELECT customer_id, sum(total)
> FROM orders
> WHERE created_at >= '2026-07-01'
> GROUP BY customer_id;|>
```

Si ejecuta de nuevo la consulta, ripgrip reemplaza el resultado. Para conservar un resultado, haga clic con el botón derecho en su pestaña
y elija **Anclar pestaña**. **Abrir en pestaña nueva** mueve el resultado a una pestaña propia, y **Comparar con…** lo compara con otro
resultado.

Si una consulta lee de una sola tabla y el resultado incluye la clave primaria, puede [editar](editing) las filas.

## Resultados debajo de las sentencias
menu: Ejecutar > Resultados debajo de sus sentencias

Con esta opción, ripgrip muestra hasta 10 filas de cada resultado debajo de la sentencia. Para ver el resultado en el panel, haga clic en
el botón de la esquina.

![Dos consultas con el resultado debajo de cada una](console-below)

## Transacciones

Con **Tx: Auto**, ripgrip hace commit de cada sentencia después de ejecutarla. Con **Tx: Manual**, usted hace commit con el botón de la
marca de verificación y rollback con el botón de la flecha que está al lado. Si deja una transacción abierta, ripgrip muestra un
recordatorio.

## Sesión y esquema

Seleccione el esquema predeterminado en la lista de la parte superior derecha. También puede cambiarlo con `USE` y `SET search_path`.

Haga clic en el nombre del origen de datos para usar la consola con otro origen de datos o con la sesión de otra consola. Las consolas con
la misma sesión comparten las tablas temporales y las transacciones.

## Parámetros

Si una consulta contiene `:name`, `?` o `$1`, ripgrip pide los valores cuando usted la ejecuta y propone los de la última ejecución.

![Dos parámetros y la consulta con sus valores](console-parameters)

Escriba los valores sin comillas, porque ripgrip las agrega. Para escribir una expresión como `now()`, marque **SQL**. Si usa otro
formato, como `${name}`, agregue un ejemplo en la configuración.

## Historial
menu: Ejecutar > Historial de consultas
key: history

El historial contiene las consultas que ha ejecutado en el origen de datos, con las más recientes al principio. Pulse {=enter} para
insertar una consulta en la consola.

![Consultas anteriores y una vista previa de la seleccionada](console-history)

## Salida

La pestaña **Salida** muestra las sentencias ejecutadas con el tiempo transcurrido, el número de filas y los mensajes del servidor. Para
ver las consultas que envía el propio ripgrip, abra **Log de SQL** en el menú **Ejecutar**.
