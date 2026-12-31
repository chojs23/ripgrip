# Usuarios y permisos

## Permisos sobre tablas y esquemas
where: Clic derecho en una tabla o un esquema > Permisos
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

Puede conceder a usuarios y roles permisos sobre una tabla o un esquema.

1. Seleccione un usuario o un rol a la izquierda.
2. Marque los permisos que desea conceder. Para revocar un permiso, desmarque su casilla.
3. Revise el SQL de la parte inferior y haga clic en **Aplicar**.

![Los permisos del rol reporting sobre orders](permissions)

Si un permiso procede de un rol, del esquema o de la propiedad del objeto, su origen se muestra junto a él.

## Usuarios y roles
where: Clic derecho en un origen de datos > Usuarios y roles

Puede crear usuarios, cambiar contraseñas y asignar roles.

: Los permisos sobre columnas individuales no se muestran, y los usuarios no se pueden renombrar. Si cambia la contraseña del usuario con el que se conecta un origen de datos, cámbiela también en el origen de datos.
