# 用户和权限

## 表和 Schema 的权限
where: 右键单击表或 Schema > 权限
for: PostgreSQL、CockroachDB、MySQL、MariaDB、SQL Server

在左侧选择用户或角色，然后勾选要授予的权限。下方显示对应的 SQL，单击**应用**即可运行。

![角色 reporting 对 orders 的权限](permissions)

如果用户通过角色、Schema 或所有者身份拥有某项权限，权限旁边会注明来源。

## 用户和角色
where: 右键单击数据源 > 用户和角色

可以创建用户、更改密码和分配角色。

: 不显示单个列的权限，也不能重命名用户。如果更改了数据源连接所用用户的密码，还需要在数据源中更改密码。
