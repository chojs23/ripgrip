# Primeros pasos

## Instalar ripgrip

| Sistema | Descarga | |
| --- | --- | --- |
| macOS | [Apple Silicon](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-macos-arm64.dmg), [Intel](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-macos-x86_64.dmg) | Abra el archivo y arrastre ripgrip a la carpeta Aplicaciones |
| Windows | [.exe](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-windows-x64-setup.exe), [.zip](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-windows-x64.zip) | Ejecute el instalador, o descomprima el archivo .zip y ejecute `ripgrip.exe` |
| Linux | [.deb](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-linux-x86_64.deb), [.AppImage](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-linux-x86_64.AppImage) | Instale el paquete, o conceda permiso de ejecución al archivo AppImage y ábralo |

En macOS, también puede instalar ripgrip con [Homebrew](https://brew.sh):

```
brew install --cask chojs23/tap/ripgrip
```

ripgrip no está notarizado por Apple. Homebrew elimina el atributo de cuarentena de la aplicación, por lo que no se muestra la advertencia de seguridad siguiente.

La primera vez que abra ripgrip, macOS y Windows mostrarán una advertencia de seguridad. Para abrirlo:

- macOS: En Ajustes del Sistema > Privacidad y seguridad, haga clic en «Abrir igualmente».
- Windows: Haga clic en «Más información» y, después, en «Ejecutar de todas formas».

Para compilar ripgrip a partir del código fuente, instale [rustup](https://rustup.rs) y ejecute el siguiente comando en la carpeta del código:

```
cargo run --release
```

## Conectarse a una base de datos
menu: Archivo > Orígenes de datos
key: sources

Para conectarse a una base de datos, agregue sus datos de conexión como origen de datos.

1. Haga clic en **Nuevo origen de datos**.
2. Seleccione el tipo de base de datos.
3. Introduzca el host, el usuario y la contraseña. Si dispone de una URL de conexión, también puede pegarla en **URL**.
4. Haga clic en **Probar conexión**.
5. Haga clic en **Aceptar**.

Los archivos de SQLite y DuckDB se pueden abrir sin agregar un origen de datos. Para ello, arrastre el archivo a la ventana o ábralo con ripgrip.

: Para obtener información sobre SSH, TLS y otras opciones de conexión, consulte [Orígenes de datos](data-sources).

## Abrir una tabla

Para ver los datos de una tabla, expanda el origen de datos en el explorador y haga doble clic en la tabla.

- Para ordenar los datos, haga clic en el nombre de una columna.
- Para editar un valor, haga doble clic en la celda. Los cambios se guardan en la base de datos cuando los [envía](editing#submit).

## Ejecutar una consulta
menu: Ejecutar > Ejecutar o enviar
key: run

1. Pulse {console.new} para abrir una consola.
2. Escriba una consulta.
3. Pulse {run}.

Se ejecuta la consulta en la que se encuentra el cursor y el resultado se muestra debajo de la consola.

![Una consola con una consulta y su resultado](overview)

## Buscar una tabla o un comando
key: go-to commands

Para buscar una tabla, una columna, una consola o un archivo, pulse {go-to} y escriba parte del nombre. Para buscar un comando o un ajuste, pulse {commands}.
