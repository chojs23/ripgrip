# Servidor MCP

Las herramientas de IA, como Claude Code y Cursor, pueden acceder a las bases de datos a través del servidor MCP de ripgrip.

## Activar el servidor
menu: Archivo > Servidor MCP

1. Marque **Activar servidor MCP**.
2. Marque los orígenes de datos que pueden usar las herramientas. Las herramientas no ven los demás orígenes de datos.
3. Haga clic en **Autoconfigurar** junto a la herramienta que utiliza y reiníciela.

![La ventana del servidor MCP con un origen de datos marcado](mcp)

**Autoconfigurar** funciona con Claude Code, Codex, Cursor y GitHub Copilot. Para otras herramientas, haga clic en **Copiar configuración** y
pegue el texto en la configuración de la herramienta.

ripgrip debe estar abierto mientras se usa la herramienta.

## Funciones disponibles

Las herramientas pueden obtener la lista de orígenes de datos y de tablas, leer la estructura de las tablas, ejecutar consultas y mostrar
planes de ejecución. Una consulta devuelve hasta 1000 filas y se detiene después de 30 segundos.

Las contraseñas no se envían. Las filas que devuelve una consulta se envían al proveedor de la herramienta de IA.

## Permitir cambios

Elija **Lectura y escritura** junto al origen de datos. ripgrip muestra cada sentencia y la ejecuta después de la confirmación. La tecla
{=enter} no ejecuta la sentencia. Si no hay respuesta en 40 segundos, la sentencia se rechaza.

: ripgrip comprueba el texto de la sentencia, por lo que no puede detectar los cambios que hace una función. Para bloquear todos los cambios,
use un usuario de base de datos sin permisos de escritura.
