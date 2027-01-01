# Configuración

![La página Apariencia](settings)

## Buscar un ajuste
menu: ripgrip > Configuración
key: settings

Para buscar un ajuste, escriba una palabra como “oscuro” o “fuente” en el campo de búsqueda.

## Apariencia

Puede cambiar el idioma, el zoom, el tema y las fuentes.

ripgrip está disponible en inglés, alemán, español, francés, coreano, japonés y chino. De forma predeterminada, se usa el idioma del sistema operativo.

## Temas #themes

Puede elegir un tema claro y un tema oscuro. En **Modo** se selecciona cuál de los dos se usa. Para seguir el ajuste del sistema operativo, seleccione **Igual que el sistema**.

Para crear un tema propio:

1. En el menú de un tema, seleccione **Editar colores**.
2. Haga clic en un color y seleccione uno nuevo. Si el tema es uno de los incluidos, los cambios se guardan en una copia.

Para compartir un tema, seleccione **Exportar…** en su menú. Para añadir un tema desde un archivo, haga clic en **Importar…**.

Un archivo de tema es un archivo JSON. Para los colores que no están en el archivo se usan los de ripgrip Light o ripgrip Dark.

```json
{
  "name": "Night",
  "mode": "dark",
  "colors": {
    "surface": "#101820",
    "keyword": "#ffb454"
  }
}
```

## Atajos

Para cambiar un atajo, haga clic en él y pulse las teclas nuevas. Puede asignar varios atajos a un comando.

![La página Atajos](settings-shortcuts)

Para usar los atajos de DataGrip o de VS Code, selecciónelos en la parte superior de la página.

## Fechas y números

En la página **Datos** puede elegir cómo se muestran las fechas, los números y NULL. Al editar o copiar datos se usan los valores originales.

## Proxy

En la página **Red** puede configurar un proxy SOCKS5 o HTTP. El proxy se usa para todas las conexiones, excepto las conexiones a `localhost`. Las conexiones por SSH usan la configuración de `~/.ssh/config`.

## Actualizaciones #updates
menu: ripgrip > Buscar actualizaciones

En la página **Versión y actualizaciones** puede ver la versión de ripgrip e instalar una nueva. ripgrip busca versiones nuevas una vez al día.

Para instalar las versiones nuevas automáticamente, seleccione **Instalar automáticamente** en **Versiones nuevas**. La actualización se instala al salir de ripgrip.

Si instaló ripgrip con un paquete `.deb`, descargue la versión nueva desde la [página de descarga](start#install).

## Exportar la configuración
menu: Archivo > Exportar configuración

Puede guardar la configuración en un archivo e importarla en otro equipo. El archivo contiene la configuración, las plantillas, los orígenes de datos y las consolas. Las contraseñas no se incluyen.

## Informe de diagnóstico
menu: Ayuda > Guardar informe de diagnóstico

Puede guardar en un archivo información que ayuda a encontrar la causa de un problema. El informe contiene las versiones de ripgrip y del sistema operativo, así como los mensajes recientes. No se incluyen SQL ni valores de los datos.
