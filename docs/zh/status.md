# 服务器状态

## 概览
where: 右键单击数据源 > 查看状态

状态页显示服务器的活动和使用情况。

![PostgreSQL 服务器的状态](status)

| 数据库 | 内容 |
| --- | --- |
| PostgreSQL、CockroachDB、Redshift、MySQL、MariaDB、SQL Server、Oracle | 会话、锁、最慢的语句 |
| Redis | 内存、客户端、慢命令 |
| ClickHouse | 正在运行的查询、变更、最慢的语句 |
| MongoDB | 正在运行的操作 |
| SQLite、DuckDB | 文件大小和设置 |
| DynamoDB | 表、索引和容量 |

状态每 5 秒刷新一次。要关闭自动刷新，请单击时钟按钮。

## 停止查询或会话

可以停止正在运行的查询，或者关闭某个会话的连接。选择会话，然后单击右侧的按钮。第一个按钮用于停止查询，第二个按钮用于关闭连接。

: 这些命令不适用于只读数据源。在 SQL Server 上，只能关闭连接。在 ClickHouse 上，只能停止查询。

## 锁

列表中包含正在等待锁的会话和持有锁的会话。

![会话之间的等待关系](locks)
