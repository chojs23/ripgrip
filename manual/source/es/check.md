# Revisión de la base de datos
Busca problemas habituales en la estructura, con la sentencia que corrige cada uno.

where: Clic derecho en un origen de datos o una base de datos > Revisar base de datos
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

![Dos claves foráneas sin índice](checkup)

| Lista | Qué falla |
| --- | --- |
| **Índices que faltan** | Una clave foránea no tiene índice, y los DELETE y los joins leen la tabla entera |
| **Índices sin usar** | Un índice hace más lenta cada escritura, pero ninguna consulta lo ha usado |
| **Duplicados** | Otro índice empieza con las mismas columnas |
| **Sin clave primaria** | Nada distingue las filas |

Seleccione una línea y haga clic en **Crear índice…** o **Eliminar índice…**. El SQL se ve antes de ejecutarse. Con **No bloquear la escritura**, los
demás pueden seguir trabajando mientras tanto.

: El uso de un índice se cuenta desde el último reinicio del servidor, y por separado en cada réplica. Espere un mes normal de trabajo antes de
eliminar uno.
