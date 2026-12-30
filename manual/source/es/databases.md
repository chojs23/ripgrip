# Bases de datos compatibles

La exploración, las consultas, la edición, los gráficos y la exportación funcionan con todas las bases de datos compatibles. La tabla
muestra qué bases de datos admiten las demás funciones. [MongoDB](mongodb), [Redis](redis) y [DynamoDB](dynamodb) tienen páginas propias.

| | PostgreSQL | CockroachDB | Redshift | MySQL, MariaDB | SQLite | SQL Server |
| --- | --- | --- | --- | --- | --- | --- |
| [Deshacer cambios ejecutados](safe-changes#undo) | sí | sí | | sí | sí | sí |
| [Planes medidos](plans#measure) | sí | sí | | sí | | sí |
| [Depurador](debugger) | sí | | | | | |
| [Modificar tablas en un cuadro de diálogo](schemas) | sí | sí | en parte | sí | sí | sí |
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

Probamos ripgrip con PostgreSQL 17, CockroachDB 25.4, MySQL 8.4, MariaDB 10.6 y 11.8, SQL Server 2022, MongoDB 8, Redis 5 a 8 y DynamoDB
Local.

Hemos desarrollado la compatibilidad con Redshift a partir de su documentación y todavía no la hemos probado con un clúster real.

## Autenticación

Puede iniciar sesión con usuario y contraseña, o con un certificado si el servidor lo admite. SSH funciona con todas las bases de datos.
ripgrip no admite los inicios de sesión de Windows y Kerberos, Microsoft Entra ni IAM para RDS y Redshift.
