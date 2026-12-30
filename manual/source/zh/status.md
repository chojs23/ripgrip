# 服务器状态

## 概览
where: 右键单击数据源 > 查看状态

ripgrip 每 5 秒刷新一次状态。单击时钟按钮可以关闭刷新。

![PostgreSQL 服务器的状态](status)

| 数据库 | 内容 |
| --- | --- |
| PostgreSQL、CockroachDB、Redshift、MySQL、MariaDB、SQL Server | 会话、锁、最慢的语句 |
| Redis | 内存、客户端、慢命令 |
| MongoDB | 正在运行的操作 |
| SQLite | 文件大小和设置 |
| DynamoDB | 表、索引和容量 |

## 停止查询或会话

选中会话。右侧的第一个按钮停止查询，第二个按钮关闭连接。停止之前，ripgrip 会显示该会话并询问。

: 只读数据源不能停止查询或会话。在 SQL Server 上只能关闭连接。

## 锁

列表显示等待锁的会话和持有锁的会话。图中，第二个会话在等待第一个，第三个会话在等待第二个。

![会话之间的等待关系](locks)
