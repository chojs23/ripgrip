# Configuración

![La página Apariencia](settings)

## Buscar un ajuste
menu: ripgrip > Configuración
key: settings

Escriba una palabra, como “oscuro” o “fuente”, en el campo de búsqueda.

## Apariencia

Puede elegir un tema claro, un tema oscuro o el ajuste del sistema. También puede cambiar los colores de cada tema y elegir las fuentes.
ripgrip está disponible en inglés, alemán, español, francés, coreano, japonés y chino.

## Atajos

Haga clic en un atajo y pulse las teclas nuevas. Un comando puede tener varios atajos. Si otro comando ya usa esas teclas, ripgrip muestra un
mensaje.

![La página Atajos](settings-shortcuts)

También puede usar los atajos de DataGrip o de VS Code. Elíjalos en la parte superior de la página.

## Fechas y números

En la página **Datos** puede elegir cómo muestra ripgrip las fechas, los números y NULL. La edición y la copia usan los valores
originales.

## Proxy

En la página **Red** puede configurar un proxy SOCKS5 o HTTP para todas las conexiones. ripgrip no lo usa para `localhost`. Las conexiones
por SSH usan la configuración de `~/.ssh/config`.

## Exportar la configuración
menu: Archivo > Exportar configuración

Este comando guarda la configuración, las plantillas, los orígenes de datos y las consolas en un archivo que puede importar en otro
equipo. El archivo no contiene contraseñas.

## Informe de diagnóstico
menu: Ayuda > Guardar informe de diagnóstico

El informe contiene las versiones de ripgrip y del sistema y los mensajes recientes. No contiene SQL ni valores. ripgrip lo guarda como
archivo y no lo envía.
