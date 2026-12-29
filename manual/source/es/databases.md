# Bases de datos compatibles
Qué funciona con cada base de datos.

Explorar, consultar, editar, dibujar gráficos y exportar funciona con todas. [MongoDB](mongodb), [Redis](redis) y [DynamoDB](dynamodb) tienen
página propia. Para las demás:

| | PostgreSQL | CockroachDB | Redshift | MySQL, MariaDB | SQLite | SQL Server |
| --- | --- | --- | --- | --- | --- | --- |
| [Deshacer cambios ejecutados](safe-changes#undo) | sí | sí | | sí | sí | sí |
| [Planes medidos](plans#measure) | sí | sí | | sí | | sí |
| [Depurador](debugger) | sí | | | | | |
| [Modificar tablas en un diálogo](schemas) | sí | sí | en parte | sí | sí | sí |
| [Diagramas](diagrams) | sí | sí | sí | sí | sí | sí |
| [Comparar estructura](compare#structure) | sí | sí | | sí | sí | sí |
| [Volcados](import-export#dumps) | sí | sí | | sí | sí | sí |
| [Datos de prueba](test-data) | sí | sí | | sí | sí | sí |
| [Buscar en los datos](search#in-data) | sí | sí | sí | sí | sí | sí |
| [Revisión de la base de datos](check) | sí | sí | | sí | sí | sí |
| [Usuarios y permisos](permissions) | sí | sí | | sí | | sí |
| [Bloqueos](status#locks) | sí | sí | sí | sí | | sí |
| [Orígenes de datos combinados](data-sources#joined) | sí | sí | sí | sí | sí | sí |

## Versiones

ripgrip se prueba con PostgreSQL 17, CockroachDB 25.4, MySQL 8.4, MariaDB 10.6 y 11.8, SQL Server 2022, MongoDB 8, Redis 5 a 8 y DynamoDB
Local.

## Redshift

La compatibilidad con Redshift se escribió a partir de su documentación. Aún no se ha probado con un clúster real.

## Inicio de sesión

Todas las bases de datos admiten usuario y contraseña, certificado si el servidor lo permite, y SSH. No se admiten los inicios de sesión
de Windows y Kerberos, Microsoft Entra ni IAM para RDS y Redshift.
