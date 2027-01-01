# Orígenes de datos

Un origen de datos contiene la información necesaria para conectarse a una base de datos, como la dirección, el usuario y las opciones de conexión. Antes de trabajar con una base de datos, debe agregar un origen de datos para ella.

![La ventana con todos los orígenes de datos, abierta en la página General](source-general)

## Agregar un origen de datos
menu: Archivo > Orígenes de datos
key: sources

1. Haga clic en **+** y seleccione el tipo de base de datos.
2. Introduzca los datos de conexión. Si pega una URL de conexión en **URL**, los demás campos se rellenan automáticamente. También se admiten las URL de JDBC y las URL `mongodb+srv`.
3. Haga clic en **Probar conexión** para comprobar la conexión y, a continuación, en **Aceptar**.

Para conectarse mediante un socket Unix, introduzca su ruta en **Host**, por ejemplo `/tmp` para PostgreSQL o `/tmp/mysql.sock` para MySQL.

Las contraseñas se guardan en el llavero del sistema operativo: Acceso a Llaveros en macOS, el Administrador de credenciales en Windows, y GNOME Keyring o KWallet en Linux. Si desmarca **Guardar contraseñas en el llavero del sistema**, deberá introducir la contraseña cada vez que inicie ripgrip.

Si un origen de datos de PostgreSQL, CockroachDB o Redshift no tiene ninguna contraseña guardada, se usa la de `~/.pgpass`.

Puede asignar un color a cada origen de datos. El color se muestra en todos los elementos que pertenecen al origen de datos.

## SSH y TLS

Si solo se puede acceder a la base de datos a través de otro servidor, indique ese servidor en **Servidor SSH**. Para la conexión se usan las claves, el agente y el archivo `~/.ssh/config` del comando `ssh`. Si deja vacío el puerto SSH o el puerto local, el puerto se selecciona automáticamente.

![La página SSH/TLS](source-ssh)

La primera vez que se conecta a un servidor SSH, se muestra la huella de su clave. Compruebe la huella y haga clic en **Conectar**. La clave se guarda entonces en `~/.ssh/known_hosts`.

En **TLS**, seleccione el modo de cifrado e indique si se debe verificar el certificado del servidor. Si es necesario, especifique un certificado de CA, un certificado de cliente y una clave de cliente. No se admiten claves de cliente protegidas con frase de contraseña.

## Opciones

En la página Opciones puede configurar los siguientes ajustes para cada origen de datos.

![La página Opciones](source-options)

| Opción | Descripción |
| --- | --- |
| **Solo lectura** | Bloquea todas las sentencias que modifican los datos o la estructura |
| **Preguntar antes de cambiar** | Muestra las sentencias que modifican algo y solicita confirmación antes de ejecutarlas |
| **Transacciones** | Determina si se hace commit de cada sentencia automáticamente o de forma manual |
| **Nivel de aislamiento** | El nivel de aislamiento de las sesiones nuevas |
| **Espera de conexión** | Tiempo que se espera a un servidor que no responde |
| **Estructura** | Determina cuándo se cargan las columnas y los índices. Con **Primero los nombres**, se cargan al usar una tabla. Con **Automático**, esto se aplica a las bases de datos con más de 5.000 tablas o 500 colecciones de MongoDB |
| **Bases de datos**, **Esquemas** | Los nombres que se cargan, por ejemplo `app_*, public`. `-*_old` excluye nombres |
| **Límite de tiempo** | Las consultas que tardan más se detienen. El límite no se aplica a las exportaciones ni a las importaciones |
| **Mantener conexión** | Envía una consulta a intervalos regulares para que los firewalls no cierren la conexión |
| **Desconexión automática** | Cierra las conexiones que no se han usado durante este tiempo |
| **Zona horaria** | Zona horaria en la que se muestran las horas |
| **SQL de inicio** | SQL que se ejecuta al comienzo de cada sesión, por ejemplo, `SET ROLE reader` |

: Para impedir los cambios por completo, conéctese con un usuario de base de datos que no tenga permiso de escritura. El SQL de inicio se guarda sin cifrar, por lo que no debe incluir contraseñas en él.

## Varias bases de datos en un servidor

Si un servidor PostgreSQL o SQL Server tiene varias bases de datos, basta con agregar un solo origen de datos. Después, puede [seleccionar las bases de datos](explorer#choose-schemas) que se muestran en el explorador.

## Consultar varios orígenes de datos
where: + > Varios orígenes de datos
for: Bases de datos SQL, solo lectura

Puede consultar tablas de distintos orígenes de datos en una sola consulta. Haga clic en **+**, seleccione **Varios orígenes de datos** y agregue los orígenes de datos. A continuación, ejecute la consulta en una consola del nuevo origen de datos.

```sql
> SELECT c.name, l.level
> FROM shop.customers c
>   JOIN crm.levels l ON l.customer = c.id;|>
```

![Un origen de datos combinado llamado all y una consulta sobre dos bases de datos](joined)

Escriba el nombre del origen de datos delante del nombre de la tabla. Si un origen de datos de MySQL no tiene ninguna base de datos especificada, agregue también el nombre de la base de datos, por ejemplo, `crm.db.table`.

: Las condiciones que afectan a una sola tabla se procesan en el servidor de esa tabla. Se leen hasta 2 000 000 de filas de cada tabla y los números decimales se convierten en números de coma flotante.

## Archivos SQL como origen de datos
where: + > Origen de datos DDL
for: Bases de datos SQL

Puede ver las tablas que crean los archivos SQL, como los archivos de migración de un proyecto, sin necesidad de una base de datos.

1. Haga clic en **+**, seleccione **Origen de datos DDL** y elija el tipo de base de datos para el que están escritos los archivos.
2. Haga clic en **Agregar carpeta…** o **Agregar archivos…** y seleccione los archivos SQL.

![Una tabla de los archivos de migración y la sentencia que la crea](ddl-data-source)

Haga doble clic en una tabla para abrir el archivo en la sentencia que la crea. Cuando se modifica un archivo, el explorador también se actualiza.

Para guardar un esquema de una base de datos como archivos SQL, haga clic con el botón derecho en el esquema y seleccione **Volcar a origen de datos DDL…**. Más adelante puede [comparar](compare#structure) el esquema con los archivos y actualizarlos.

: Los archivos se leen por orden de nombre, por ejemplo `V2` antes que `V10`. Los archivos de más de 20 MB se omiten.

## Bases de datos en AWS
where: + > Buscar en cuenta de AWS

Puede buscar bases de datos de RDS, Aurora, ElastiCache y DynamoDB en su cuenta de AWS y agregarlas como orígenes de datos.

1. Seleccione un perfil de AWS y las regiones en las que desea buscar.
2. En la lista, seleccione las bases de datos que desea agregar.

Las contraseñas y los servidores SSH se deben introducir manualmente.

## Importar conexiones
where: + > Importar conexiones

Puede importar las conexiones de DBeaver y TablePlus, y las bases de datos de un archivo de Docker Compose.

1. Haga clic en **+** y seleccione **Importar conexiones…**. Se muestran las conexiones de DBeaver y TablePlus de este equipo.
2. Para importar desde un archivo, haga clic en **Elegir un archivo…** y seleccione `data-sources.json` de DBeaver, `Connections.plist` de TablePlus o un archivo de Docker Compose.
3. Seleccione las conexiones que desea importar y haga clic en **Importar**.

![Conexiones de DBeaver y de un archivo de Docker Compose](import-connections)

Las contraseñas de DBeaver y Docker Compose también se importan. Las de las conexiones de TablePlus se deben introducir manualmente.

## Desconectar
where: Clic derecho en un origen de datos > Desconectar
key: explorer.disconnect

Los orígenes de datos conectados se marcan con un punto verde en el explorador. Puede cerrar todas las conexiones de un origen de datos. En las transacciones abiertas se hace rollback.

## Carpetas y orden

Puede organizar los orígenes de datos en carpetas. Haga clic en el botón **+** del explorador para crear una carpeta y, a continuación, arrastre los orígenes de datos a ella. Para cambiar el orden, arrastre un origen de datos hacia arriba o hacia abajo.

Para compartir la configuración de un origen de datos con otra persona, seleccione el origen de datos y pulse {=secondary-c}. Cuando la otra persona pega el texto copiado en su explorador, se agrega el mismo origen de datos. La contraseña no se copia.
