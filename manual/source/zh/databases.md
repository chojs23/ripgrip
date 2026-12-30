# 支持的数据库

浏览、查询、编辑、图表和导出适用于所有支持的数据库。下表列出其他功能适用的数据库。[MongoDB](mongodb)、[Redis](redis) 和 [DynamoDB](dynamodb) 有单独的页面。

| | PostgreSQL | CockroachDB | Redshift | MySQL、MariaDB | SQLite | SQL Server |
| --- | --- | --- | --- | --- | --- | --- |
| [撤销已执行的更改](safe-changes#undo) | 支持 | 支持 | | 支持 | 支持 | 支持 |
| [测量查询](plans#measure) | 支持 | 支持 | | 支持 | | 支持 |
| [调试器](debugger) | 支持 | | | | | |
| [在对话框中修改表](schemas) | 支持 | 支持 | 部分支持 | 支持 | 支持 | 支持 |
| [关系图](diagrams) | 支持 | 支持 | 支持 | 支持 | 支持 | 支持 |
| [对比结构](compare#structure) | 支持 | 支持 | | 支持 | 支持 | 支持 |
| [转储](import-export#dumps) | 支持 | 支持 | | 支持 | 支持 | 支持 |
| [测试数据](test-data) | 支持 | 支持 | | 支持 | 支持 | 支持 |
| [在数据中查找](search#in-data) | 支持 | 支持 | 支持 | 支持 | 支持 | 支持 |
| [数据库检查](check) | 支持 | 支持 | | 支持 | 支持 | 支持 |
| [用户和权限](permissions) | 支持 | 支持 | | 支持 | | 支持 |
| [锁](status#locks) | 支持 | 支持 | 支持 | 支持 | | 支持 |
| [联合数据源](data-sources#joined) | 支持 | 支持 | 支持 | 支持 | 支持 | 支持 |

## 测试过的版本

我们用以下版本测试 ripgrip：PostgreSQL 17、CockroachDB 25.4、MySQL 8.4、MariaDB 10.6 和 11.8、SQL Server 2022、MongoDB 8、Redis 5 至 8，以及 DynamoDB Local。

Redshift 支持是我们根据 Redshift 文档开发的，尚未在实际集群上测试。

## 身份验证

可以使用用户名和密码登录。如果服务器支持，也可以使用证书。SSH 适用于所有数据库。ripgrip 不支持 Windows 和 Kerberos 登录、Microsoft Entra，以及 RDS 和 Redshift 的 IAM。
