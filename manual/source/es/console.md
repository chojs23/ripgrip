# Consola de consultas
Una consola es un texto con SQL que pertenece a un origen de datos. Se guarda mientras se escribe y sigue ahí después de reiniciar.

![Una consola después de tres sentencias, una de ellas con error](console-ran)

## Ejecutar
menu: Ejecutar > Ejecutar o enviar
key: run

{run} ejecuta la sentencia donde está el cursor, o lo que esté seleccionado. El marco verde lo muestra antes de pulsar la tecla.

Después aparece una marca junto a cada sentencia ejecutada y, al final, el tiempo que tardó. Si una falló, pase el puntero sobre su marca
para leer el error. Ambas cosas desaparecen al cambiar la sentencia.

Dentro de una subconsulta, ripgrip pregunta qué parte ejecutar:

![La elección entre la subconsulta y la sentencia completa](console-choose)

En **Configuración** > **Editor SQL** se puede fijar que tome siempre la sentencia completa, la consulta más interna, todo a partir del
cursor o el texto entero.

El botón cuadrado junto a la flecha verde detiene una consulta.

## Resultados

Cada consulta tiene su propia pestaña en la parte inferior, con el nombre de su tabla. Un comentario encima de la consulta le da un nombre mejor:

```sql
-- Mejores clientes desde julio
> SELECT customer_id, sum(total)
> FROM orders
> WHERE created_at >= '2026-07-01'
> GROUP BY customer_id;|>
```

La siguiente ejecución reemplaza los resultados. Para conservar uno, haga clic derecho en su pestaña y elija **Anclar pestaña**, o
**Abrir en pestaña nueva** para sacarlo del panel. **Comparar con…** muestra las diferencias con otro resultado.

Si una consulta lee de una sola tabla y contiene su clave primaria, el resultado se puede [editar](editing).

## Resultados debajo de sus sentencias
menu: Ejecutar > Resultados debajo de sus sentencias

Muestra hasta 10 filas de cada resultado dentro del texto, como en un notebook. El botón de la esquina pasa el resultado al panel.

![Dos consultas, cada una con su resultado debajo](console-below)

## Transacciones

**Tx: Auto** hace commit de cada sentencia por separado. Con **Tx: Manual** nada es definitivo hasta hacer clic en la marca de
verificación. La flecha de al lado hace rollback de todo. ripgrip avisa si una transacción se queda abierta.

## Sesión y esquema

La lista de arriba a la derecha define a qué esquema pertenecen los nombres sin prefijo. `USE` y `SET search_path` también lo cambian.

Con un clic en el origen de datos, la consola pasa a ejecutarse en otro, o en la sesión de otra consola. Dos consolas en la misma sesión
comparten tablas temporales y transacciones.

## Parámetros

Una consulta con `:name`, `?` o `$1` pide los valores. La vez siguiente ya aparecen los últimos.

![Dos parámetros, y la consulta con sus valores](console-parameters)

Las comillas se ponen solas donde hacen falta. Marque **SQL** para escribir una expresión como `now()`. Para otras formas, como `${name}`,
agregue un ejemplo en la configuración.

## Historial
menu: Ejecutar > Historial de consultas
key: history

Todo lo que se ha ejecutado en este origen de datos, lo más reciente primero. {=enter} pone una consulta en la consola.

![Consultas anteriores, y la vista previa de la seleccionada](console-history)

## Salida

La pestaña **Salida** registra cada sentencia con su tiempo, el número de filas y los mensajes del servidor. **Log de SQL**, en el menú
**Ejecutar**, contiene además las consultas que envía el propio ripgrip.
