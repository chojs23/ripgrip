# Users and permissions

## Permissions on tables and schemas #object
where: Right-click a table or schema > Permissions
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

Select a user or role on the left and tick the permissions to grant. The SQL is shown below. Click **Apply** to run it.

![The permissions of the role reporting on orders](permissions)

If the user has a permission through a role, the schema or ownership, this is shown beside the permission.

## Users and roles #users
where: Right-click a data source > Users and Roles

You can create users, change passwords and assign roles.

: Permissions on individual columns are not shown, and users cannot be renamed. If you change the password of the user that
the data source connects with, change it in the data source too.
