# Consola de consultas

Una consola es un editor en el que puede escribir y ejecutar SQL. Cada consola pertenece a un origen de datos y su texto se guarda automáticamente. Para cambiar el nombre de una consola, haga clic en ella con el botón derecho en el explorador y seleccione **Renombrar…**.

![Una consola después de tres sentencias, una de ellas con un error](console-ran)

## Ejecutar sentencias
menu: Ejecutar > Ejecutar o enviar
key: run

Pulse {run} para ejecutar la sentencia en la que se encuentra el cursor. Si ha seleccionado texto, solo se ejecuta la selección. La sentencia que se va a ejecutar aparece dentro de un marco verde.

Una vez ejecutada la sentencia, el estado se muestra delante de ella y el tiempo transcurrido, detrás. Si se ha producido un error, sitúe el puntero sobre el icono de estado para ver el mensaje.

Si el cursor está dentro de una subconsulta, puede elegir entre ejecutar la subconsulta o la sentencia completa.

![La elección entre la subconsulta y la sentencia completa](console-choose)

Para ejecutar siempre la misma parte, vaya a **Configuración** > **Editor SQL** y seleccione una de las siguientes opciones:

- La sentencia completa en la que se encuentra el cursor
- La consulta más interna en la que se encuentra el cursor
- Todo el texto desde la sentencia del cursor hasta el final
- El texto completo

Para detener una consulta en curso, haga clic en el botón cuadrado situado junto a **Ejecutar**.

## Resultados

Los resultados de las consultas se muestran en pestañas debajo de la consola. De forma predeterminada, cada pestaña lleva el nombre de la tabla. Si escribe un comentario encima de la consulta, se usa el comentario como nombre.

```sql
-- Mejores clientes desde julio
> SELECT customer_id, sum(total)
> FROM orders
> WHERE created_at >= '2026-07-01'
> GROUP BY customer_id;|>
```

Si vuelve a ejecutar la consulta, el nuevo resultado reemplaza al anterior. Haga clic con el botón derecho en la pestaña de un resultado para usar los siguientes comandos:

- **Anclar pestaña** conserva el resultado cuando se vuelve a ejecutar la consulta.
- **Abrir en pestaña nueva** mueve el resultado a una pestaña independiente.
- **Comparar con…** compara el resultado con otro.

Si el resultado procede de una sola tabla e incluye la clave primaria, puede [editar](editing) los datos directamente en el resultado.

Para ver la consulta de un resultado, haga clic en **Mostrar consulta** en la barra de herramientas. Puede copiar la consulta o seleccionar **Ir a la consulta** para encontrarla en la consola.

## Resultados debajo de las sentencias
menu: Ejecutar > Resultados debajo de sus sentencias

Si activa esta opción, se muestran hasta 10 filas de cada resultado justo debajo de la sentencia. Para ver el resultado en el panel, haga clic en el botón situado en la esquina del resultado.

![Dos consultas con el resultado debajo de cada una](console-below)

## Transacciones

De forma predeterminada está seleccionado **Tx: Auto** y se hace commit de cada sentencia después de ejecutarla. Para ejecutar varias sentencias en una misma transacción, seleccione **Tx: Manual**. En este caso, puede hacer commit con el botón de la marca de verificación y rollback con el botón de la flecha situado al lado. El nivel de aislamiento se selecciona en la misma lista.

En PostgreSQL, si una sentencia falla, solo se hace rollback de esa sentencia y puede continuar la transacción.

Si una transacción permanece abierta durante mucho tiempo, se muestra una notificación. Si cierra una consola con una transacción abierta, se hace rollback de la transacción.

## Sesión y esquema

Seleccione el esquema predeterminado en la lista de la parte inferior derecha del editor. El esquema predeterminado también cambia al ejecutar `USE` o `SET search_path`.

Para usar la consola con otro origen de datos, haga clic en el nombre del origen de datos. Allí también puede seleccionar la sesión de otra consola. Las consolas que usan la misma sesión comparten las tablas temporales y las transacciones.

## Parámetros

Si una consulta contiene parámetros como `:name`, `?` o `$1`, al ejecutarla se abre una ventana para introducir los valores.

![Dos parámetros y la consulta con sus valores](console-parameters)

Las comillas se agregan automáticamente. Para introducir una expresión SQL como `now()`, marque **SQL**. Si desea usar parámetros en otro formato, como `${name}`, agregue un ejemplo del formato en la configuración.

## Historial
menu: Ejecutar > Historial de consultas
key: history

Puede ver las consultas que ha ejecutado en un origen de datos, empezando por la más reciente. Seleccione una consulta y pulse {=enter} para insertarla en la consola o {=shift-delete} para eliminarla del historial.

![Consultas anteriores y una vista previa de la seleccionada](console-history)

## Salida

La pestaña **Salida** muestra las sentencias ejecutadas junto con el tiempo transcurrido, el número de filas y los mensajes del servidor. Para ver las consultas que ripgrip ejecuta internamente, seleccione **Log de SQL** en el menú **Ejecutar**.
