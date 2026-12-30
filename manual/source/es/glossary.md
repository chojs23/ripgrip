# Glosario

Bloqueo #lock
: Impide que varias sesiones modifiquen la misma tabla o fila al mismo tiempo. Consulte [Bloqueos](status#locks).

Cambios pendientes #pending-changes
: Cambios que ha realizado en una tabla, pero que todavía no ha [enviado](editing#submit).

Carpeta agregada #attached-folder
: Carpeta de su equipo que se muestra en el panel [Archivos](files#folders).

Clave foránea virtual #virtual-foreign-key
: Relación entre tablas que se guarda solo [en ripgrip](tables#follow).

Consola #console
: Editor para escribir SQL que se ejecuta en un origen de datos. Consulte [Consola de consultas](console).

DDL
: Lenguaje de definición de datos (del inglés Data Definition Language). Es el SQL que crea tablas, vistas y otros objetos.

Dialecto #dialect
: Variante de SQL que usa una base de datos. Se selecciona automáticamente según el tipo del origen de datos.

Enviar #submit
: Guardar en la base de datos los cambios que ha realizado en una tabla.

Esquema #schema
: Grupo de tablas con nombre dentro de una base de datos. En MySQL, un esquema es lo mismo que una base de datos.

MCP
: Model Context Protocol. Protocolo que usan las herramientas de IA para conectarse a otros programas. Consulte [Servidor MCP](mcp).

Origen de datos #data-source
: Información necesaria para conectarse a una base de datos. Consulte [Orígenes de datos](data-sources).

Origen de datos combinado #joined-data-source
: Origen de datos con el que puede consultar tablas de [varios orígenes de datos](data-sources#joined) en una sola consulta.

Parámetro #parameter
: Marcador de posición para un valor en una consulta, como `:name`. El valor se introduce [al ejecutar la consulta](console#parameters).

Plan #plan
: Orden y métodos con los que una base de datos procesa una consulta. Consulte [Planes de ejecución](plans).

Plantilla #template
: SQL que se puede insertar escribiendo [un nombre corto](editor#templates).

Sentencia #statement
: Comando SQL individual que termina en punto y coma.

Sesión #session
: Conexión a un servidor de bases de datos. Cada sesión tiene su propia configuración, sus tablas temporales y sus transacciones.

Transacción #transaction
: Grupo de sentencias para las que se hace commit o rollback de forma conjunta.
