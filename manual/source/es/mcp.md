# Servidor MCP
Permite que herramientas de IA como Claude Code o Cursor consulten las bases de datos a través de ripgrip.

## Activarlo
menu: Archivo > Servidor MCP

1. Marque **Activar servidor MCP**.
2. Marque los orígenes de datos que la herramienta puede usar. Los demás no los ve.
3. Haga clic en **Autoconfigurar** junto a la herramienta y reiníciela.

![La ventana del servidor MCP, con un origen de datos marcado](mcp)

ripgrip conoce Claude Code, Codex, Cursor y GitHub Copilot. Para otra herramienta, **Copiar configuración** copia los datos que necesita.

ripgrip tiene que estar abierto mientras la herramienta lo usa.

## Qué puede hacer una herramienta

Puede listar orígenes de datos y tablas, leer su estructura, ejecutar consultas y pedir planes. Una consulta devuelve hasta 1000 filas y se detiene a
los 30 segundos.

Las contraseñas no se envían nunca. Lo que lee una consulta llega al servicio que hay detrás de la herramienta, así que cuidado con los datos de
clientes.

## Permitir que escriba

Elija **Lectura y escritura** junto a un origen de datos. ripgrip muestra cada sentencia antes de ejecutarla y espera. {=enter} no la confirma. Sin
respuesta en 40 segundos, se rechaza.

: La comprobación se basa en el texto de la sentencia y no ve lo que hace una función por dentro. Lo más seguro es un usuario de base de datos sin
permisos de escritura.
