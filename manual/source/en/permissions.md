# Users and permissions

## Permissions on tables and schemas #object
where: Right-click a table or schema > Permissions
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

Select a user or role on the left and tick the permissions to grant. Check the SQL below and click **Apply** to run it.

![The permissions of the role reporting on orders](permissions)

If a permission comes from a role, the schema or ownership, you see the origin beside it.

## Users and roles #users
where: Right-click a data source > Users and Roles

You can create users, change passwords and assign roles.

: ripgrip does not show permissions on individual columns, and you cannot rename users. If you change the password of the user that
the data source connects with, change it in the data source too.
