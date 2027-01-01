# Bases de datos compatibles

Con todas las bases de datos compatibles puede ver y editar datos, ejecutar consultas, crear gráficos y exportar datos. Las demás funciones dependen de la base de datos, como se muestra en la siguiente tabla. Para [MongoDB](mongodb), [Redis](redis) y [DynamoDB](dynamodb), consulte las páginas correspondientes.

| | PostgreSQL | CockroachDB | Redshift | MySQL, MariaDB | SQLite | DuckDB | ClickHouse | SQL Server | Oracle |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| [Deshacer cambios ejecutados](safe-changes#undo) | sí | sí | | sí | sí | sí | | sí | sí |
| [Planes medidos](plans#measure) | sí | sí | | sí | | sí | | sí | |
| [Depurador](debugger) | sí | | | | | | | | |
| [Modificar tablas en un cuadro de diálogo](schemas) | sí | sí | en parte | sí | sí | sí | en parte | sí | sí |
| [Diagramas](diagrams) | sí | sí | sí | sí | sí | sí | sí | sí | sí |
| [Comparar estructuras](compare#structure) | sí | sí | | sí | sí | sí | | sí | sí |
| [Archivos SQL como origen de datos](data-sources#sql-files) | sí | sí | en parte | sí | sí | sí | sí | sí | sí |
| [Volcados](import-export#dumps) | sí | sí | | sí | sí | sí | | sí | sí |
| [Datos de prueba](test-data) | sí | sí | | sí | sí | sí | sí | sí | sí |
| [Buscar en los datos](search#in-data) | sí | sí | sí | sí | sí | sí | sí | sí | sí |
| [Revisión de la base de datos](check) | sí | sí | | sí | sí | | | sí | sí |
| [Usuarios y permisos](permissions) | sí | sí | | sí | | | | sí | |
| [Bloqueos](status#locks) | sí | sí | sí | sí | | | | sí | sí |
| [Orígenes de datos combinados](data-sources#joined) | sí | sí | sí | sí | sí | sí | sí | sí | sí |

## Versiones probadas

ripgrip se prueba con PostgreSQL 17, CockroachDB 25.4, ClickHouse 24.8 a 26.12, MySQL 8.4, MariaDB 10.6 y 11.8, SQL Server 2022, Oracle 21c y 26ai, MongoDB 8, Redis 5 a 8 y DynamoDB Local.

La compatibilidad con Redshift se basa en la documentación de Redshift. Todavía no se ha probado con un clúster real.

## DuckDB

DuckDB 2.0 está incluido en ripgrip. Seleccione un archivo, o deje **Archivo** vacío para trabajar en memoria. Las tablas en memoria se eliminan al cerrar ripgrip.

: Mientras un archivo de DuckDB está abierto en ripgrip, otros programas no pueden abrirlo. Para compartir el archivo con programas que solo lo leen, seleccione **Solo lectura** en la página Opciones del origen de datos.

## ClickHouse

ripgrip se conecta a ClickHouse por HTTP, en el puerto 8123, o en el 8443 con TLS.

Puede editar filas en la pestaña de una tabla. ClickHouse no tiene transacciones, por lo que los cambios se guardan uno a uno. No se pueden cambiar las columnas de la clave de ordenación ni las filas repetidas.

: Las versiones de ClickHouse anteriores a la 26.3 muestran las horas almacenadas en la zona horaria del servidor, aunque seleccione otra **Zona horaria** en las opciones.

## Oracle

ripgrip se conecta a Oracle 12 o posterior, sin el cliente de Oracle. El controlador de Oracle incluido todavía es una versión beta.

Escriba el nombre del servicio o el SID en **Servicio**. Para iniciar sesión como administrador, escriba un usuario como `sys as sysdba`.

Oracle confirma la transacción con cada cambio de la estructura, por lo que esos cambios no se pueden deshacer con rollback.

Para ver el [estado del servidor](status), el usuario necesita el permiso `SELECT ANY DICTIONARY` o el rol `SELECT_CATALOG_ROLE`.

: En los servidores anteriores a la versión 23, una consulta puede llamar a una función que cambia datos, aunque el origen de datos sea de **Solo lectura**.

## Autenticación

Puede iniciar sesión con un nombre de usuario y una contraseña. Si el servidor lo admite, también puede usar un certificado. Las conexiones por SSH están disponibles para todas las bases de datos.

Para SQL Server, también puede seleccionar uno de los siguientes métodos en **Inicio de sesión**, en la página «Opciones» del origen de datos:

- **Azure CLI**: la cuenta de Microsoft Entra con la que ha iniciado sesión en `az`
- **Navegador (Entra ID)**: una cuenta de Microsoft Entra que selecciona en el navegador. Requiere el ID de cliente de una aplicación con el URI de redirección `http://localhost`
- **Entidad de servicio**: una aplicación de Microsoft Entra, con su ID de cliente y su secreto de cliente
- **Cuenta de Windows**: la cuenta del usuario actual, en Windows
- **Kerberos**: el tique de `kinit`, en macOS y Linux

Los inicios de sesión con Microsoft Entra y con la cuenta de Windows todavía no se han probado con Azure SQL ni en un dominio de Windows real.

No se admite la autenticación de IAM para RDS y Redshift.
