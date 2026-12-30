# Users and permissions

## Permissions on tables and schemas #object
where: Right-click a table or schema > Permissions
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

You can grant users and roles permissions on a table or schema.

1. Select a user or role on the left.
2. Select the permissions to grant. To revoke a permission, clear its checkbox.
3. Check the SQL at the bottom and click **Apply**.

![The permissions of the role reporting on orders](permissions)

If a permission comes from a role, the schema or ownership, its origin is displayed beside it.

## Users and roles #users
where: Right-click a data source > Users and Roles

You can create users, change passwords and assign roles.

: Permissions on individual columns are not displayed, and users cannot be renamed. If you change the password of the user that a data source connects with, change the password in the data source as well.
