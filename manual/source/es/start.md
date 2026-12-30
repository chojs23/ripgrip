# Primeros pasos

## Instalar ripgrip

| Sistema | Archivo | |
| --- | --- | --- |
| macOS | `.dmg` | Abra el archivo y arrastre ripgrip a la carpeta Aplicaciones |
| Windows | `setup.exe` | Ejecute el instalador |
| Linux | `.deb` o `.AppImage` | Instale el paquete, o dé permiso de ejecución al archivo AppImage y ábralo |

Para compilar ripgrip a partir del código fuente, instale [rustup](https://rustup.rs) y ejecute este comando en la carpeta del
código:

```
cargo run --release
```

## Conectarse a una base de datos
menu: Archivo > Orígenes de datos
key: sources

1. Haga clic en **Nuevo origen de datos**.
2. Elija el tipo de base de datos y escriba el host, el usuario y la contraseña. También puede pegar una URL de conexión.
3. Haga clic en **Probar conexión**. ripgrip muestra la versión del servidor o, si la conexión falla, el error.
4. Haga clic en **Aceptar**.

Para abrir un archivo SQLite, arrástrelo a la ventana o ábralo con ripgrip. No es necesario agregar antes un origen de datos.

: Encontrará las opciones de SSH y TLS, entre otras, en [Orígenes de datos](data-sources).

## Abrir una tabla

Expanda el origen de datos en el explorador y haga doble clic en una tabla. Haga clic en el nombre de una columna para ordenar las filas
por ella, o doble clic en una celda para editarla. ripgrip guarda los cambios en la base de datos cuando usted los
[envía](editing#submit).

## Ejecutar una consulta
menu: Ejecutar > Ejecutar o enviar
key: run

Pulse {console.new} para abrir una consola, escriba una consulta y pulse {run}. ripgrip ejecuta la sentencia en la que está el cursor y
muestra el resultado debajo de la consola.

![Una consola con una consulta y su resultado](overview)

## Buscar una tabla o un comando
key: go-to commands

Pulse {go-to} y escriba una parte del nombre para buscar una tabla, una columna, una consola o un archivo. Con {commands} puede buscar
comandos y ajustes.
