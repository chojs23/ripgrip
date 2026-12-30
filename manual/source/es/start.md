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

: Las opciones de SSH y TLS, entre otras, se describen en [Orígenes de datos](data-sources).

## Abrir una tabla

Expanda el origen de datos en el explorador y haga doble clic en una tabla. Para ordenar las filas por una columna, haga clic en el
nombre de la columna. Para editar una celda, haga doble clic en ella. Los cambios se guardan en la base de datos al
[enviarlos](editing#submit).

## Ejecutar una consulta
menu: Ejecutar > Ejecutar o enviar
key: run

Pulse {console.new} para abrir una consola, escriba una consulta y pulse {run}. Se ejecuta la sentencia en la que está el cursor, y
el resultado se abre debajo de la consola.

![Una consola con una consulta y su resultado](overview)

## Buscar una tabla o un comando
key: go-to commands

Para buscar una tabla, una columna, una consola o un archivo, pulse {go-to} y escriba una parte del nombre. Para buscar un comando o
un ajuste, pulse {commands}.
