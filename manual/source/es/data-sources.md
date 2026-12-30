# Orígenes de datos

Un origen de datos contiene la información necesaria para conectarse a una base de datos, como la dirección, el usuario y las opciones de conexión. Antes de trabajar con una base de datos, debe agregar un origen de datos para ella.

![La ventana con todos los orígenes de datos, abierta en la página General](source-general)

## Agregar un origen de datos
menu: Archivo > Orígenes de datos
key: sources

1. Haga clic en **+** y seleccione el tipo de base de datos.
2. Introduzca los datos de conexión. Si pega una URL de conexión en **URL**, los demás campos se rellenan automáticamente. También se admiten las URL de JDBC y las URL `mongodb+srv`.
3. Haga clic en **Probar conexión** para comprobar la conexión y, a continuación, en **Aceptar**.

Las contraseñas se guardan en el llavero del sistema operativo: Acceso a Llaveros en macOS, el Administrador de credenciales en Windows, y GNOME Keyring o KWallet en Linux. Si desmarca **Guardar contraseñas en el llavero del sistema**, deberá introducir la contraseña cada vez que inicie ripgrip.

Puede asignar un color a cada origen de datos. El color se muestra en todos los elementos que pertenecen al origen de datos. Por ejemplo, puede usar el rojo para una base de datos de producción y así distinguirla de una base de datos de prueba.

## SSH y TLS

Si solo se puede acceder a la base de datos a través de otro servidor, indique ese servidor en **Servidor SSH**. Para la conexión se usan las claves, el agente y el archivo `~/.ssh/config` del comando `ssh`. Si deja vacío el puerto SSH o el puerto local, el puerto se selecciona automáticamente.

![La página SSH/TLS](source-ssh)

Solo es posible conectarse a un servidor SSH cuya clave de host sea conocida. Si todavía no lo es, conéctese una vez al servidor con `ssh` desde un terminal.

En **TLS**, seleccione el modo de cifrado e indique si se debe verificar el certificado del servidor. Si es necesario, especifique un certificado de CA, un certificado de cliente y una clave de cliente. No se admiten claves de cliente protegidas con frase de contraseña.

## Opciones

En la página Opciones puede configurar los siguientes ajustes para cada origen de datos.

![La página Opciones](source-options)

| Opción | Descripción |
| --- | --- |
| **Solo lectura** | Bloquea todas las sentencias que modifican los datos o la estructura |
| **Preguntar antes de cambiar** | Muestra las sentencias que modifican algo y solicita confirmación antes de ejecutarlas |
| **Transacciones** | Determina si se hace commit de cada sentencia automáticamente o de forma manual |
| **Espera de conexión** | Tiempo que se espera a un servidor que no responde |
| **Límite de tiempo** | Las consultas que tardan más se detienen. El límite no se aplica a las exportaciones ni a las importaciones |
| **Mantener conexión** | Envía una consulta a intervalos regulares para que los firewalls no cierren la conexión |
| **Desconexión automática** | Cierra las conexiones que no se han usado durante este tiempo |
| **Zona horaria** | Zona horaria en la que se muestran las horas |
| **SQL de inicio** | SQL que se ejecuta al comienzo de cada sesión, por ejemplo, `SET ROLE reader` |

: La opción de solo lectura evita cambios accidentales. Para impedir los cambios por completo, conéctese con un usuario de base de datos que no tenga permiso de escritura. El SQL de inicio se guarda sin cifrar, por lo que no debe incluir contraseñas en él.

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

## Bases de datos en AWS
where: + > Buscar en cuenta de AWS

Puede buscar bases de datos de RDS, Aurora, ElastiCache y DynamoDB en su cuenta de AWS y agregarlas como orígenes de datos.

1. Seleccione un perfil de AWS y las regiones en las que desea buscar.
2. En la lista, seleccione las bases de datos que desea agregar.

AWS no proporciona contraseñas ni servidores SSH, por lo que debe introducirlos manualmente.

## Carpetas y orden

Puede organizar los orígenes de datos en carpetas. Haga clic en el botón **+** del explorador para crear una carpeta y, a continuación, arrastre los orígenes de datos a ella. Para cambiar el orden, arrastre un origen de datos hacia arriba o hacia abajo.

Para compartir la configuración de un origen de datos con otra persona, seleccione el origen de datos y pulse {=secondary-c}. Cuando la otra persona pega el texto copiado en su explorador, se agrega el mismo origen de datos. La contraseña no se copia.
