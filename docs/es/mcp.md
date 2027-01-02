# Servidor MCP

Con el servidor MCP, las herramientas de IA como Claude Code y Cursor pueden consultar las bases de datos que ha agregado a ripgrip. El servidor MCP está desactivado de forma predeterminada.

## Activar el servidor
menu: Archivo > Servidor MCP

1. Marque **Activar servidor MCP**.
2. Marque los orígenes de datos que pueden usar las herramientas de IA.
3. Haga clic en **Autoconfigurar** junto a su herramienta de IA.
4. Reinicie la herramienta de IA.

![La ventana del servidor MCP con un origen de datos marcado](mcp)

**Autoconfigurar** está disponible para Claude Code, Codex, Cursor y GitHub Copilot. Para conectar otra herramienta, haga clic en **Copiar configuración** y pegue el texto copiado en la configuración de la herramienta.

ripgrip debe estar abierto mientras usa la herramienta de IA.

## Funciones disponibles

Las herramientas de IA pueden hacer lo siguiente:

- Obtener la lista de los orígenes de datos y las tablas
- Ver la estructura de las tablas
- Ejecutar consultas
- Ver planes de ejecución

Cada consulta devuelve un máximo de 1000 filas. Las consultas que tardan más de 30 segundos se detienen.

Las contraseñas no se transmiten a las herramientas de IA. Los datos que devuelve una consulta se envían al proveedor de la herramienta de IA.

Las herramientas de IA también pueden consultar las demás bases de datos del servidor de un origen de datos marcado, siempre que su usuario de base de datos tenga acceso a ellas.

## Permitir cambios

De forma predeterminada, las herramientas de IA solo pueden leer datos. Para permitir también cambios, seleccione **Lectura y escritura** junto al origen de datos.

Cuando una herramienta de IA intenta modificar datos, la sentencia se muestra en una ventana de confirmación. Si no responde en 40 segundos, la solicitud se rechaza.

: Solo se comprueba el texto de la sentencia, por lo que no se pueden detectar los cambios que se realizan dentro de una función. Para impedir los cambios por completo, conéctese con un usuario de base de datos que no tenga permiso de escritura.
