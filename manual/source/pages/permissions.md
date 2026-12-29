# Users and permissions
See who may do what, and change it.

## Permissions on an object #object
where: Right-click a table or schema > Permissions
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

Choose a user or role on the left, and tick what they may do. The SQL is below, and nothing happens before **Apply**.

![The permissions of the role reporting on orders](permissions)

A permission can also come from a role, from the whole schema, or from being the owner. ripgrip says so beside it.

## Users and roles #users
where: Right-click a data source > Users and Roles

Create users, change their password and put them into roles.

: Permissions on single columns are not shown. Users can't be renamed. If you change the password of the user
that you connect with, change it in the data source as well.
