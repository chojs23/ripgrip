# Bases de datos compatibles

La exploración, las consultas, la edición, los gráficos y la exportación funcionan con todas las bases de datos compatibles. La tabla
muestra qué bases de datos admiten las demás funciones. [MongoDB](mongodb), [Redis](redis) y [DynamoDB](dynamodb) se describen en sus
propias páginas.

| | PostgreSQL | CockroachDB | Redshift | MySQL, MariaDB | SQLite | SQL Server |
| --- | --- | --- | --- | --- | --- | --- |
| [Deshacer cambios ejecutados](safe-changes#undo) | sí | sí | | sí | sí | sí |
| [Planes medidos](plans#measure) | sí | sí | | sí | | sí |
| [Depurador](debugger) | sí | | | | | |
| [Modificar tablas en un cuadro de diálogo](schemas) | sí | sí | parcialmente | sí | sí | sí |
| [Diagramas](diagrams) | sí | sí | sí | sí | sí | sí |
| [Comparar estructuras](compare#structure) | sí | sí | | sí | sí | sí |
| [Volcados](import-export#dumps) | sí | sí | | sí | sí | sí |
| [Datos de prueba](test-data) | sí | sí | | sí | sí | sí |
| [Buscar en los datos](search#in-data) | sí | sí | sí | sí | sí | sí |
| [Revisión de la base de datos](check) | sí | sí | | sí | sí | sí |
| [Usuarios y permisos](permissions) | sí | sí | | sí | | sí |
| [Bloqueos](status#locks) | sí | sí | sí | sí | | sí |
| [Orígenes de datos combinados](data-sources#joined) | sí | sí | sí | sí | sí | sí |

## Versiones probadas

ripgrip se prueba con PostgreSQL 17, CockroachDB 25.4, MySQL 8.4, MariaDB 10.6 y 11.8, SQL Server 2022, MongoDB 8, Redis 5 a 8 y DynamoDB
Local.

La compatibilidad con Redshift se basa en la documentación de Redshift. Todavía no se ha probado con un clúster real.

## Autenticación

Puede iniciar sesión con usuario y contraseña, o con un certificado si el servidor lo admite. SSH funciona con todas las bases de datos. No se
admiten los inicios de sesión de Windows y Kerberos, Microsoft Entra ni IAM para RDS y Redshift.
