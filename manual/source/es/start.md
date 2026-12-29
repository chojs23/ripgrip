# Primeros pasos
De una ventana vacía al primer resultado.

## Instalar

| Sistema | Archivo | |
| --- | --- | --- |
| macOS | `.dmg` | Ábralo y arrastre ripgrip a Aplicaciones |
| Windows | `setup.exe` | Ejecútelo |
| Linux | `.deb` o `.AppImage` | Instale el paquete, o dé permiso de ejecución a la AppImage e iníciela |

Con [rustup](https://rustup.rs) en el equipo, también se puede compilar:

```
cargo run --release
```

## Conectar con una base de datos
menu: Archivo > Orígenes de datos
key: sources

1. Haga clic en **Nuevo origen de datos**.
2. Elija el tipo de base de datos. Indique host, usuario y contraseña, o pegue una URL completa.
3. Haga clic en **Probar conexión**. Aparece la versión del servidor, o la causa del fallo.
4. Haga clic en **Aceptar**.

Un archivo SQLite no necesita origen de datos. Suéltelo en la ventana o ábralo con ripgrip.

: SSH, TLS y las demás opciones están en [Orígenes de datos](data-sources).

## Ver una tabla

Abra el origen de datos en el explorador de la izquierda y haga doble clic en una tabla. Un clic en el nombre de una columna ordena
las filas, y un clic en una celda la selecciona. Con doble clic se edita. No se escribe nada hasta [enviar los cambios](editing#submit).

## Ejecutar una consulta
menu: Ejecutar > Ejecutar o enviar
key: run

Abra una consola con {console.new}, escriba una consulta y pulse {run}.

```sql
> SELECT city, count(*)
> FROM customers
> GROUP BY city;|>

SELECT * FROM orders;
```

El marco verde indica qué se va a ejecutar: la sentencia donde está el cursor. El resultado se abre debajo.

## Encontrar cualquier cosa
key: go-to commands

{go-to} busca tablas, columnas, consolas y archivos por una parte del nombre. {commands} busca comandos y ajustes, y muestra sus
atajos.
