# Orígenes de datos
Un origen de datos es una conexión guardada: dónde está la base de datos, con qué usuario se entra y cuánto cuidado debe tener ripgrip.

![La ventana con todos los orígenes de datos, en la página General](source-general)

## Agregar uno
menu: Archivo > Orígenes de datos
key: sources

Haga clic en **+** y elija el tipo de base de datos. Si tiene una URL, péguela en **URL** y los demás campos se rellenan solos. También
valen las URL de JDBC y `mongodb+srv`.

Las contraseñas se guardan en el llavero del sistema: Llaveros en macOS, el Administrador de credenciales en Windows, GNOME Keyring o
KWallet en Linux. Si **Guardar contraseñas en el llavero del sistema** no está marcado, ripgrip las pide después de cada inicio.

El color marca todo lo que pertenece al origen de datos. Rojo para producción es una buena costumbre.

## SSH y TLS

Rellene **Servidor SSH** si solo se llega a la base de datos a través de otra máquina. ripgrip usa las mismas claves, el mismo agente y la
misma configuración que el comando `ssh`, incluido `~/.ssh/config`. El servidor tiene que ser un host conocido, así que conéctese antes una
vez con `ssh` en un terminal.

![La página SSH/TLS](source-ssh)

El puerto SSH y el puerto local se eligen automáticamente si se dejan vacíos.

**TLS** define cómo se cifra la conexión y si se verifica el certificado. Se puede indicar un certificado de CA propio y un certificado de
cliente con su clave. Aquí no sirven las claves con frase de contraseña.

## Opciones

Son propias de cada origen de datos. Todas se pueden dejar como están.

![La página Opciones](source-options)

| Opción | Qué hace |
| --- | --- |
| **Solo lectura** | Rechaza todo lo que cambia datos o estructura |
| **Preguntar antes de cambiar** | Muestra cada cambio y espera la respuesta |
| **Transacciones** | Hace commit de cada sentencia, o espera a que se le indique |
| **Espera de conexión** | Cuánto se espera a un servidor que no responde |
| **Límite de tiempo** | Detiene las consultas que tardan más. No afecta a exportaciones ni importaciones |
| **Mantener conexión** | Envía de vez en cuando una consulta pequeña para que un firewall no corte la conexión |
| **Desconexión automática** | Cierra las conexiones que ya no se usan |
| **Zona horaria** | Muestra las horas en una zona distinta de la del servidor |
| **SQL de inicio** | Se ejecuta al empezar cada sesión, por ejemplo `SET ROLE reader` |

: La opción de solo lectura protege de los descuidos. Contra la mala intención, use un usuario de base de datos sin permisos de
escritura. El SQL de inicio se guarda como texto sin cifrar, así que no ponga contraseñas en él.

## Varias bases de datos en un servidor

PostgreSQL, SQL Server y otros tienen muchas bases de datos en un mismo servidor. Deje **Base de datos** como está y elija en el explorador
[cuáles quiere ver](explorer#choose-schemas).

## Consultar varios orígenes de datos a la vez
where: + > Varios orígenes de datos
for: Bases de datos SQL, solo para leer

Un origen de datos combinado no tiene servidor propio. Permite que una sola consulta lea de otros orígenes:

```sql
> SELECT c.name, l.level
> FROM shop.customers c
>   JOIN crm.levels l ON l.customer = c.id;|>
```

![Un origen de datos combinado llamado all, y una consulta sobre dos bases de datos](joined)

Primero va el nombre del origen de datos y después la tabla. Si un origen de MySQL no tiene base de datos, escriba `crm.db.table`.

: Las condiciones sobre una sola tabla se comprueban en su propio servidor. Se leen hasta 2 000 000 de filas de cada tabla. Los
decimales se convierten por el camino en números de coma flotante.

## Bases de datos en AWS
where: + > Buscar en cuenta de AWS

Elija un perfil de la configuración de AWS y las regiones donde buscar. ripgrip lista las bases de datos de RDS, Aurora, ElastiCache y
DynamoDB, y agrega las que se marquen. AWS no informa de contraseñas ni de servidores SSH; hay que rellenarlos a mano.

## Carpetas y orden

El **+** del explorador también crea carpetas. Arrastre orígenes de datos a ellas, o hacia arriba y hacia abajo. Para pasarle un origen de
datos a otra persona, cópielo con {=secondary-c}; la otra persona pega el texto en su explorador. La contraseña no va incluida.
