# Orígenes de datos

Un origen de datos es una conexión guardada con una base de datos.

![La ventana con todos los orígenes de datos, abierta en la página General](source-general)

## Agregar un origen de datos
menu: Archivo > Orígenes de datos
key: sources

Haga clic en **+** y elija el tipo de base de datos. Si tiene una URL de conexión, péguela en **URL** y ripgrip completará los demás
campos. También funcionan las URL de JDBC y las URL `mongodb+srv`.

ripgrip guarda las contraseñas en el llavero del sistema: Acceso a Llaveros en macOS, el Administrador de credenciales en Windows, y GNOME
Keyring o KWallet en Linux. Si desmarca **Guardar contraseñas en el llavero del sistema**, ripgrip pide la contraseña después de cada
inicio.

Puede asignar un color a cada origen de datos, por ejemplo el rojo a las bases de datos de producción. ripgrip marca con ese color todo lo
que pertenece al origen de datos.

## SSH y TLS

Si solo puede acceder a la base de datos a través de otro servidor, indíquelo en **Servidor SSH**. ripgrip usa las mismas claves, el mismo
agente y el mismo archivo `~/.ssh/config` que el comando `ssh`. El servidor debe estar entre los hosts conocidos. Si no lo está, conéctese
a él una vez con `ssh` desde la línea de comandos.

![La página SSH/TLS](source-ssh)

Si deja vacío el puerto SSH o el puerto local, ripgrip elige uno.

En **TLS**, elija el modo de cifrado y si ripgrip debe verificar el certificado del servidor. También puede indicar un certificado de CA,
un certificado de cliente y una clave de cliente. ripgrip no admite claves protegidas con frase de contraseña.

## Opciones

Cada origen de datos tiene sus propias opciones.

![La página Opciones](source-options)

| Opción | Descripción |
| --- | --- |
| **Solo lectura** | Bloquea todas las sentencias que modifican los datos o la estructura |
| **Preguntar antes de cambiar** | Muestra cada cambio y lo ejecuta cuando usted lo confirma |
| **Transacciones** | Indica si ripgrip hace commit de cada sentencia o si lo hace usted |
| **Espera de conexión** | Tiempo de espera cuando un servidor no responde |
| **Límite de tiempo** | Detiene las consultas que tardan más. Las exportaciones y las importaciones no tienen límite |
| **Mantener conexión** | Envía una consulta a intervalos regulares para que los firewalls no cierren la conexión |
| **Desconexión automática** | Cierra la conexión tras el tiempo de inactividad definido |
| **Zona horaria** | Zona horaria con la que ripgrip muestra las horas |
| **SQL de inicio** | SQL que se ejecuta al comienzo de cada sesión, por ejemplo `SET ROLE reader` |

: La opción de solo lectura evita cambios accidentales. Para bloquear todos los cambios, use un usuario de base de datos sin permisos de
escritura. ripgrip guarda el SQL de inicio sin cifrar, así que no escriba contraseñas en él.

## Varias bases de datos en un servidor

Un solo origen de datos basta para un servidor PostgreSQL o SQL Server con varias bases de datos. Elija [en el
explorador](explorer#choose-schemas) las que desea ver.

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

: El servidor de cada tabla evalúa las condiciones que solo afectan a esa tabla. ripgrip carga hasta 2 000 000 de filas de cada tabla y
convierte los números decimales en números de coma flotante.

## Bases de datos en AWS
where: + > Buscar en cuenta de AWS

Elija un perfil de AWS y las regiones en las que desea buscar. ripgrip muestra las bases de datos de RDS, Aurora, ElastiCache y DynamoDB
que encuentra y agrega las que usted marque. AWS no proporciona contraseñas ni servidores SSH, por lo que debe introducirlos usted.

## Carpetas y orden

Puede crear carpetas con el botón **+** del explorador. Arrastre un origen de datos a una carpeta para colocarlo en ella, o hacia arriba o
hacia abajo para cambiar el orden.

Para compartir un origen de datos, selecciónelo y pulse {=secondary-c}. La otra persona puede pegar el texto copiado en su explorador. El
texto no contiene la contraseña.
