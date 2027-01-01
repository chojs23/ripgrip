# Revisión de la base de datos

where: Clic derecho en un origen de datos o una base de datos > Revisar base de datos
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, Oracle, SQLite

Puede detectar problemas frecuentes en los índices y las claves, y crear el SQL para corregirlos.

![Dos claves foráneas sin índice](checkup)

| Lista | Problema |
| --- | --- |
| **Índices que faltan** | Una clave foránea no tiene índice. Las eliminaciones y los joins leen toda la tabla |
| **Índices sin usar** | Ninguna consulta usa el índice. Solo ralentiza la escritura |
| **Duplicados** | Otro índice empieza con las mismas columnas |
| **Sin clave primaria** | La tabla no tiene ninguna clave que identifique sus filas |

Seleccione un elemento y haga clic en **Crear índice…** o en **Eliminar índice…** para ver el SQL que se va a ejecutar. Si marca **No bloquear la escritura**, otros usuarios podrán escribir en la tabla mientras se ejecuta la sentencia.

: La lista **Índices sin usar** se basa en las estadísticas de uso del servidor. La fecha de la parte superior derecha, por ejemplo, “Desde 2026-12-01”, indica cuándo empezó a contar el servidor. Si la fecha es reciente, la lista puede contener índices que son necesarios. En MySQL, MariaDB y SQL Server, las estadísticas se restablecen cada vez que se reinicia el servidor. El uso en las réplicas se cuenta por separado.
