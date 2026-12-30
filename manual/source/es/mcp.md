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

Mantenga ripgrip abierto mientras usa la herramienta.

## Funciones disponibles

Las herramientas pueden obtener la lista de orígenes de datos y de tablas, leer la estructura de las tablas, ejecutar consultas y mostrar
planes de ejecución. Una consulta devuelve hasta 1000 filas. ripgrip detiene las consultas que tardan más de 30 segundos.

ripgrip no envía las contraseñas. La herramienta de IA envía a su proveedor las filas que devuelve una consulta.

## Permitir cambios

Elija **Lectura y escritura** junto al origen de datos. ripgrip muestra cada sentencia y la ejecuta cuando usted la confirma. La tecla
{=enter} no ejecuta la sentencia. Si no responde en 40 segundos, ripgrip rechaza la sentencia.

: ripgrip comprueba el texto de la sentencia, por lo que no puede detectar los cambios que hace una función. Para bloquear todos los cambios,
use un usuario de base de datos sin permisos de escritura.
