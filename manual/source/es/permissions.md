# Usuarios y permisos

## Permisos sobre tablas y esquemas
where: Clic derecho en una tabla o un esquema > Permisos
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

Seleccione un usuario o un rol a la izquierda y marque los permisos que desea conceder. El SQL se muestra debajo. Haga clic en **Aplicar**
para ejecutarlo.

![Los permisos del rol reporting sobre orders](permissions)

Cuando un permiso procede de un rol, del esquema o de la propiedad del objeto, se indica junto a él.

## Usuarios y roles
where: Clic derecho en un origen de datos > Usuarios y roles

Puede crear usuarios, cambiar contraseñas y asignar roles.

: Los permisos sobre columnas individuales no se muestran, y los usuarios no se pueden renombrar. Si cambia la contraseña del usuario con el
que se conecta el origen de datos, cámbiela también en el origen de datos.
