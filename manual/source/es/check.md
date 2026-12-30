# Revisión de la base de datos

where: Clic derecho en un origen de datos o una base de datos > Revisar base de datos
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

La revisión busca problemas frecuentes en los índices y las claves y genera el SQL para corregirlos.

![Dos claves foráneas sin índice](checkup)

| Lista | Problema |
| --- | --- |
| **Índices que faltan** | Una clave foránea no tiene índice, por lo que las eliminaciones y los joins leen toda la tabla |
| **Índices sin usar** | El índice hace más lenta la escritura, pero ninguna consulta lo usa |
| **Duplicados** | Otro índice empieza con las mismas columnas |
| **Sin clave primaria** | La tabla no tiene una clave que identifique sus filas |

Seleccione una línea y haga clic en **Crear índice…** o **Eliminar índice…**. ripgrip muestra el SQL antes de ejecutarlo. Si marca **No bloquear
la escritura**, otros usuarios pueden escribir en la tabla mientras se ejecuta la sentencia.

: Para **Índices sin usar**, el servidor cuenta el uso desde la fecha que aparece arriba a la derecha, por ejemplo “Desde 2026-12-01”. MySQL, MariaDB y SQL Server vuelven a empezar después de cada reinicio. Si la fecha es reciente, la lista puede contener índices que usted necesita. Cada réplica cuenta su propio uso.
