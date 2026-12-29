# Usuarios y permisos
Quién puede hacer qué, y cómo cambiarlo.

## Permisos sobre un objeto
where: Clic derecho en una tabla o un esquema > Permisos
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

Elija a la izquierda un usuario o rol y marque lo que puede hacer. Debajo está el SQL, y no ocurre nada hasta pulsar **Aplicar**.

![Los permisos del rol reporting sobre orders](permissions)

Un permiso también puede venir de un rol, del esquema entero o de ser el propietario. ripgrip lo indica al lado.

## Usuarios y roles
where: Clic derecho en un origen de datos > Usuarios y roles

Aquí se crean usuarios, se cambia su contraseña y se les asignan roles.

: No se muestran los permisos sobre columnas sueltas. Los usuarios no se pueden renombrar. Si cambia la contraseña del usuario con el que se
conecta, cámbiela también en el origen de datos.
