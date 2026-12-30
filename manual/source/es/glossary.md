# Glosario

Bloqueo #lock
: Mecanismo que impide que otras sesiones modifiquen una tabla o una fila al mismo tiempo. Consulte [Bloqueos](status#locks).

Cambios pendientes #pending-changes
: Cambios en una tabla que todavía no se han [enviado](editing#submit).

Carpeta agregada #attached-folder
: Carpeta del equipo que se muestra en el panel [Archivos](files#folders).

Clave foránea virtual #virtual-foreign-key
: Vínculo entre dos tablas que se guarda [solo en ripgrip](tables#follow).

Consola #console
: Texto guardado con SQL que pertenece a un origen de datos. Consulte [Consola de consultas](console).

DDL
: Lenguaje de definición de datos (data definition language), es decir, el SQL que crea tablas, vistas y otros objetos.

Dialecto #dialect
: Variante de SQL que usa una base de datos. ripgrip la selecciona según el tipo del origen de datos.

Enviar #submit
: Guardar los cambios pendientes en la base de datos.

Esquema #schema
: Grupo de tablas con nombre dentro de una base de datos. En MySQL, un esquema es lo mismo que una base de datos.

MCP
: Model Context Protocol, un protocolo que usan las herramientas de IA para acceder a otros programas. Consulte [Servidor MCP](mcp).

Origen de datos #data-source
: Conexión guardada con una base de datos. Consulte [Orígenes de datos](data-sources).

Origen de datos combinado #joined-data-source
: Origen de datos que lee de [varios orígenes de datos](data-sources#joined) en una sola consulta.

Parámetro #parameter
: Marcador de posición en una consulta, como `:name`. Su valor se escribe [al ejecutar la consulta](console#parameters).

Plan #plan
: Pasos con los que el servidor ejecuta una consulta. Consulte [Planes de ejecución](plans).

Plantilla #template
: Fragmento de SQL con marcadores de posición que se inserta mediante [su nombre](editor#templates).

Sentencia #statement
: Comando SQL completo que termina en punto y coma.

Sesión #session
: Conexión con el servidor que tiene su propia configuración, sus tablas temporales y su transacción.

Transacción #transaction
: Grupo de sentencias para las que se hace commit o rollback en conjunto.
