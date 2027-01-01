# Archivos

## Abrir y guardar
menu: Archivo > Abrir archivo SQL
key: file.open file.save

Puede abrir archivos SQL, y editarlos y ejecutarlos como una consola. También puede arrastrar un archivo a la ventana o abrirlo desde un terminal o el administrador de archivos. En la parte inferior derecha del editor, seleccione el origen de datos en el que se debe ejecutar el archivo.

Si el archivo se modifica con otro programa, se recarga automáticamente. Si también ha modificado el archivo en ripgrip, puede elegir qué versión desea conservar.

La codificación y los saltos de línea del archivo se muestran en la barra de estado. Haga clic en ellos para cambiarlos.

## Carpetas
menu: Archivo > Agregar carpeta

Si agrega una carpeta con archivos SQL, la carpeta se muestra en el panel **Archivos**. En el panel puede crear, renombrar y eliminar archivos.

Para ejecutar los archivos SQL de una carpeta siempre en el mismo origen de datos, haga clic con el botón derecho en la carpeta y seleccione **Origen de datos**. También puede elegir el origen de datos de un solo archivo.

## Consultar archivos de datos
menu: Archivo > Consultar archivos de datos

Puede consultar archivos Parquet, CSV y JSON con SQL sin importarlos a una base de datos. Seleccione los archivos, o haga clic con el botón derecho en un archivo del panel **Archivos** y seleccione **Consultar con SQL**. Los archivos Parquet también se pueden arrastrar a la ventana.

![Una consulta sobre un archivo Parquet](data-files)

Los archivos se leen con [DuckDB](databases#duckdb). En la consulta, escriba la ruta de un archivo en lugar de una tabla. `*` representa cualquier parte del nombre, por ejemplo, `'/data/sales-*.parquet'`.

## Archivos CSV como tablas

Puede editar un archivo CSV como si fuera una tabla. Abra el archivo y haga clic en **Editar como tabla**. Después de editar celdas o de agregar y eliminar filas, pulse {file.save} para guardar el archivo.

: Todas las líneas deben tener el mismo número de campos. El archivo puede ocupar hasta 100 MB.

## Versiones anteriores
menu: Editar > Versiones anteriores

Puede restaurar versiones anteriores de las consolas y los archivos. Las versiones se conservan durante 30 días y se guarda como máximo una por minuto. Compare una versión anterior con el texto actual y restaure líneas individuales o el texto completo.

Para restaurar un archivo eliminado, cree un archivo vacío con el mismo nombre y abra sus versiones anteriores.

## Línea de comandos

Desde un terminal puede abrir, comparar y combinar archivos, inspeccionar y formatear SQL, y gestionar orígenes de datos.

```
ripgrip report.sql --line 20
ripgrip diff old.sql new.sql
ripgrip merge ours.sql theirs.sql base.sql merged.sql
ripgrip inspect queries/
ripgrip format report.sql
ripgrip sources
```

Para ver todos los comandos y opciones, escriba `ripgrip --help`.

En macOS, cree primero un enlace al programa:

```
sudo ln -s /Applications/ripgrip.app/Contents/MacOS/ripgrip /usr/local/bin/ripgrip
```

Para usar ripgrip como editor de Git, escriba el siguiente comando:

```
git config --global core.editor "ripgrip --wait"
```

Para resolver conflictos de fusión de Git en ripgrip, escriba los siguientes comandos. Después, use `git mergetool -t ripgrip`.

```
git config --global mergetool.ripgrip.cmd 'ripgrip merge "$LOCAL" "$REMOTE" "$BASE" "$MERGED"'
git config --global mergetool.ripgrip.trustExitCode true
```
