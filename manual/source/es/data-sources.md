# Orígenes de datos

Un origen de datos es una conexión guardada con una base de datos.

![La ventana con todos los orígenes de datos, abierta en la página General](source-general)

## Agregar un origen de datos
menu: Archivo > Orígenes de datos
key: sources

Haga clic en **+** y elija el tipo de base de datos. Si tiene una URL de conexión, péguela en **URL** y ripgrip completará los demás
campos. También se admiten las URL de JDBC y las URL `mongodb+srv`.

Las contraseñas se guardan en el llavero del sistema. En macOS es Acceso a Llaveros; en Windows, el Administrador de credenciales; y en
Linux, GNOME Keyring o KWallet. Si desmarca **Guardar contraseñas en el llavero del sistema**, ripgrip pide la contraseña después de cada
inicio.

Puede asignar un color a cada origen de datos. El color se muestra en todos los elementos que pertenecen al origen de datos. Por ejemplo,
puede usar el rojo para las bases de datos de producción.

## SSH y TLS

Si solo se puede acceder a la base de datos a través de otro servidor, indique ese servidor en **Servidor SSH**. ripgrip usa las mismas
claves, el mismo agente y el mismo archivo `~/.ssh/config` que el comando `ssh`. El servidor debe estar entre los hosts conocidos. Si no
lo está, conéctese a él una vez con `ssh` desde la línea de comandos.

![La página SSH/TLS](source-ssh)

Si deja vacíos el puerto SSH y el puerto local, se eligen automáticamente.

En **TLS** se definen el modo de cifrado y la verificación del certificado del servidor. También puede indicar un certificado de CA, un
certificado de cliente y una clave de cliente. No se admiten claves protegidas con frase de contraseña.

## Opciones

Las opciones se aplican a un solo origen de datos.

![La página Opciones](source-options)

| Opción | Descripción |
| --- | --- |
| **Solo lectura** | Bloquea todas las sentencias que modifican los datos o la estructura |
| **Preguntar antes de cambiar** | Muestra cada cambio y lo ejecuta después de la confirmación |
| **Transacciones** | Determina si el commit de las sentencias es automático o manual |
| **Espera de conexión** | Tiempo de espera cuando un servidor no responde |
| **Límite de tiempo** | Detiene las consultas que tardan más. No se aplica a las exportaciones ni a las importaciones |
| **Mantener conexión** | Envía una consulta a intervalos regulares para que los firewalls no cierren la conexión |
| **Desconexión automática** | Cierra la conexión cuando no se ha usado durante el tiempo definido |
| **Zona horaria** | Zona horaria en la que se muestran las horas |
| **SQL de inicio** | SQL que se ejecuta al comienzo de cada sesión, por ejemplo `SET ROLE reader` |

: La opción de solo lectura evita cambios accidentales. Para impedir por completo los cambios, use un usuario de base de datos sin
permisos de escritura. El SQL de inicio se guarda sin cifrar, por lo que no debe contener contraseñas.

## Varias bases de datos en un servidor

Para un servidor PostgreSQL o SQL Server con varias bases de datos basta con un solo origen de datos. Las bases de datos que se muestran se
eligen [en el explorador](explorer#choose-schemas).

## Consultar varios orígenes de datos
where: + > Varios orígenes de datos
for: Bases de datos SQL, solo lectura

Un origen de datos combinado lee de otros orígenes de datos, de modo que una sola consulta puede usar tablas de todos ellos.

```sql
> SELECT c.name, l.level
> FROM shop.customers c
>   JOIN crm.levels l ON l.customer = c.id;|>
```

![Un origen de datos combinado llamado all y una consulta sobre dos bases de datos](joined)

Escriba el nombre del origen de datos delante del nombre de la tabla. Si un origen de datos de MySQL no tiene definida una base de
datos, escriba `crm.db.table`.

: Las condiciones sobre una sola tabla se evalúan en el servidor de la tabla. De cada tabla se cargan hasta 2 000 000 de filas. Los
números decimales se convierten en números de coma flotante.

## Bases de datos en AWS
where: + > Buscar en cuenta de AWS

Elija un perfil de AWS y las regiones en las que desea buscar. ripgrip muestra las bases de datos de RDS, Aurora, ElastiCache y DynamoDB
que encuentra y agrega las que usted marque. AWS no proporciona contraseñas ni servidores SSH, por lo que es necesario introducirlos
manualmente.

## Carpetas y orden

El botón **+** del explorador también permite crear carpetas. Arrastre un origen de datos a una carpeta para colocarlo en ella, o hacia
arriba o hacia abajo para cambiar el orden.

Para compartir un origen de datos, selecciónelo y pulse {=secondary-c}. La otra persona puede pegar el texto copiado en su explorador. El
texto no contiene la contraseña.
