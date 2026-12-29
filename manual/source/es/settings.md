# Configuración
Apariencia, comportamiento y atajos.

![La página Apariencia](settings)

## Buscar un ajuste
menu: ripgrip > Configuración
key: settings

Escriba una palabra en el campo de búsqueda, por ejemplo “oscuro” o “fuente”.

## Apariencia

Claro, oscuro o igual que el sistema. Cada color se puede cambiar por separado en los dos temas, y también las fuentes. ripgrip está disponible en
español y otros seis idiomas.

## Atajos

Haga clic en un atajo y pulse el nuevo. Un comando puede tener varios. ripgrip avisa si otro comando usa el mismo.

![La página Atajos](settings-shortcuts)

Arriba también se pueden elegir los atajos de DataGrip o VS Code.

## Fechas y números

En **Datos** se elige cómo se ven las fechas, los números y NULL. Solo cambia la visualización. Al editar y copiar se usa el valor real.

## Proxy

En **Red** se configura un proxy SOCKS5 o HTTP para todas las conexiones. No se usa para `localhost`, y las conexiones con SSH siguen
`~/.ssh/config`.

## Pasar a otro equipo
menu: Archivo > Exportar configuración

Escribe en un archivo la configuración, las plantillas, los orígenes de datos y las consolas. Las contraseñas no se incluyen.

## Si algo falla
menu: Ayuda > Guardar informe de diagnóstico

El informe contiene las versiones de ripgrip y del sistema y los últimos mensajes, pero nada de SQL ni valores. Solo se guarda, no se envía.
