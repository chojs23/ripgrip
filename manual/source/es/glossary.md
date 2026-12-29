# Glosario
Palabras que usan este manual y ripgrip.

Bloqueo #lock
: Lo que una sesión retiene de una tabla o fila para que otras no la cambien al mismo tiempo. Véase [Bloqueos](status#locks).

Cambios pendientes #pending-changes
: Ediciones de una tabla que aún no se han [enviado](editing#submit).

Carpeta agregada #attached-folder
: Una carpeta del equipo que aparece en el panel [Archivos](files#folders).

Clave foránea virtual #virtual-foreign-key
: Una relación entre dos tablas que [solo conoce ripgrip](tables#follow).

Consola #console
: Un texto con SQL que pertenece a un origen de datos y se guarda solo. Véase [Consola de consultas](console).

DDL
: El SQL que crea una tabla, una vista u otro objeto. Son las siglas de “data definition language”, lenguaje de definición de datos.

Dialecto #dialect
: La variante de SQL que habla una base de datos. ripgrip la elige según el origen de datos.

Enviar #submit
: Escribir en la base de datos todos los cambios pendientes.

Esquema #schema
: Un grupo de tablas con nombre dentro de una base de datos. En MySQL, esquema y base de datos son lo mismo.

MCP
: Model Context Protocol, la forma en que las herramientas de IA usan otros programas. Véase [Servidor MCP](mcp).

Origen de datos #data-source
: Una conexión guardada con una base de datos. Véase [Orígenes de datos](data-sources).

Origen de datos combinado #joined-data-source
: Un origen de datos que lee de otros [en una sola consulta](data-sources#joined).

Parámetro #parameter
: Un hueco en una consulta, como `:name`, cuyo valor pide ripgrip [al ejecutarla](console#parameters).

Plan #plan
: Los pasos que da un servidor para responder a una consulta. Véase [Planes de ejecución](plans).

Plantilla #template
: Un fragmento de SQL con huecos que se inserta con [un nombre corto](editor#templates).

Sentencia #statement
: Un comando completo de SQL, hasta su punto y coma.

Sesión #session
: Una conexión con el servidor, con su propia configuración, tablas temporales y transacción.

Transacción #transaction
: Varias sentencias que surten efecto juntas o no surten ninguno.
