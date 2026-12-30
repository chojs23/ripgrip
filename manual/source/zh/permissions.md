# 用户和权限

## 表和 Schema 的权限
where: 右键单击表或 Schema > 权限
for: PostgreSQL、CockroachDB、MySQL、MariaDB、SQL Server

可以向用户和角色授予表或 Schema 的权限。

1. 在左侧选择用户或角色。
2. 勾选要授予的权限。要撤销某项权限，请取消勾选对应的复选框。
3. 检查底部的 SQL，然后单击**应用**。

![角色 reporting 对 orders 的权限](permissions)

如果权限来自角色、Schema 或所有者身份，则会在旁边显示其来源。

## 用户和角色
where: 右键单击数据源 > 用户和角色

可以创建用户、更改密码和分配角色。

: 不显示单个列的权限，也无法重命名用户。如果更改了数据源连接时所用用户的密码，请同时在数据源中更改密码。
