# 支持的数据库

对于所有支持的数据库，都可以查看和编辑数据、运行查询、创建图表以及导出数据。其他功能是否可用取决于数据库，如下表所示。有关 [MongoDB](mongodb)、[Redis](redis) 和 [DynamoDB](dynamodb) 的信息，请参阅相应的页面。

| | PostgreSQL | CockroachDB | Redshift | MySQL、MariaDB | SQLite | DuckDB | ClickHouse | SQL Server | Oracle |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| [撤销已执行的更改](safe-changes#undo) | 支持 | 支持 | | 支持 | 支持 | 支持 | | 支持 | 支持 |
| [测量查询](plans#measure) | 支持 | 支持 | | 支持 | | 支持 | | 支持 | |
| [调试器](debugger) | 支持 | | | | | | | | |
| [在对话框中修改表](schemas) | 支持 | 支持 | 部分支持 | 支持 | 支持 | 支持 | 部分支持 | 支持 | 支持 |
| [关系图](diagrams) | 支持 | 支持 | 支持 | 支持 | 支持 | 支持 | 支持 | 支持 | 支持 |
| [对比结构](compare#structure) | 支持 | 支持 | | 支持 | 支持 | 支持 | | 支持 | 支持 |
| [将 SQL 文件用作数据源](data-sources#sql-files) | 支持 | 支持 | 部分支持 | 支持 | 支持 | 支持 | 支持 | 支持 | 支持 |
| [转储](import-export#dumps) | 支持 | 支持 | | 支持 | 支持 | 支持 | | 支持 | 支持 |
| [测试数据](test-data) | 支持 | 支持 | | 支持 | 支持 | 支持 | 支持 | 支持 | 支持 |
| [在数据中查找](search#in-data) | 支持 | 支持 | 支持 | 支持 | 支持 | 支持 | 支持 | 支持 | 支持 |
| [数据库检查](check) | 支持 | 支持 | | 支持 | 支持 | | | 支持 | 支持 |
| [用户和权限](permissions) | 支持 | 支持 | | 支持 | | | | 支持 | |
| [锁](status#locks) | 支持 | 支持 | 支持 | 支持 | | | | 支持 | 支持 |
| [联合数据源](data-sources#joined) | 支持 | 支持 | 支持 | 支持 | 支持 | 支持 | 支持 | 支持 | 支持 |

## 测试过的版本

ripgrip 已在以下版本上经过测试：PostgreSQL 17、CockroachDB 25.4、ClickHouse 24.8 至 26.12、MySQL 8.4、MariaDB 10.6 和 11.8、SQL Server 2022、Oracle 21c 和 26ai、MongoDB 8、Redis 5 至 8，以及 DynamoDB Local。

对 Redshift 的支持基于 Redshift 官方文档，尚未在实际集群上测试。

## DuckDB

ripgrip 已内置 DuckDB 2.0。选择一个文件，或者将**文件**留空，在内存中工作。关闭 ripgrip 后，内存中的表会被删除。

: 在 ripgrip 中打开 DuckDB 文件期间，其他程序无法打开该文件。要与只读取该文件的程序共用，请在数据源的“选项”页面上选择**只读**。

## ClickHouse

ripgrip 通过 HTTP 连接 ClickHouse，端口为 8123，使用 TLS 时为 8443。

可以在表的标签页中编辑行。ClickHouse 没有事务，因此更改会逐条保存。排序键中的列以及内容完全相同的重复行无法更改。

: 在 26.3 之前的 ClickHouse 版本中，即使在选项中选择了其他**时区**，已存储的时间仍按服务器的时区显示。

## Oracle

可以连接 Oracle 12 或更高版本，无需安装 Oracle 客户端。内置的 Oracle 驱动程序仍是测试版。

在**服务**中输入服务名称或 SID。要以管理员身份登录，请输入类似 `sys as sysdba` 的用户。

Oracle 每次更改结构都会提交事务，因此结构更改无法回滚。

要查看[服务器状态](status)，用户需要 `SELECT ANY DICTIONARY` 权限或 `SELECT_CATALOG_ROLE` 角色。

: 在 23 之前的服务器版本上，即使数据源为**只读**，查询仍可以调用会更改数据的函数。

## 身份验证

可以使用用户名和密码登录。如果服务器支持，也可以使用证书。所有数据库都可以通过 SSH 连接。

对于 SQL Server，还可以在数据源“选项”页的**登录方式**中选择以下方式：

- **Azure CLI**：已登录 `az` 的 Microsoft Entra 账户
- **浏览器 (Entra ID)**：在浏览器中选择的 Microsoft Entra 账户。需要一个重定向 URI 为 `http://localhost` 的应用的客户端 ID
- **服务主体**：Microsoft Entra 中的应用，使用其客户端 ID 和客户端密码
- **Windows 帐户**：当前用户的帐户（Windows）
- **Kerberos**：通过 `kinit` 获取的票据（macOS、Linux）

使用 Microsoft Entra 和 Windows 帐户的登录尚未在 Azure SQL 和真实的 Windows 域中测试。

不支持 RDS 和 Redshift 的 IAM 身份验证。
