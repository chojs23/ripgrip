# 术语表

DDL
: 数据定义语言（Data Definition Language），用于创建表、视图和其他对象的 SQL。

MCP
: 模型上下文协议（Model Context Protocol），AI 工具连接其他程序时使用的协议。请参阅 [MCP 服务器](mcp)。

Schema #schema
: 数据库中由多张表组成的命名分组。在 MySQL 中，Schema 等同于数据库。

参数 #parameter
: 查询中值的占位符，例如 `:name`。参数值在[运行查询时](console#parameters)输入。

待写入的更改 #pending-changes
: 已在表中进行但尚未[写入](editing#submit)的更改。

方言 #dialect
: 数据库使用的 SQL 变体。方言会根据数据源的类型自动选择。

会话 #session
: 与数据库服务器的一个连接。每个会话都有自己的设置、临时表和事务。

控制台 #console
: 用于编写 SQL 并在数据源上运行的编辑器。请参阅[查询控制台](console)。

联合数据源 #joined-data-source
: 可以在一条查询中使用[多个数据源](data-sources#joined)中的表的数据源。

模板 #template
: 输入[简短的名称](editor#templates)即可插入的 SQL。

事务 #transaction
: 一起提交或一起回滚的一组语句。

数据源 #data-source
: 连接数据库所需的信息。请参阅[数据源](data-sources)。

锁 #lock
: 防止多个会话同时更改同一张表或同一行的机制。请参阅[锁](status#locks)。

添加的文件夹 #attached-folder
: 显示在[文件列表](files#folders)面板中的本机文件夹。

写入 #submit
: 将在表中所做的更改保存到数据库。

虚拟外键 #virtual-foreign-key
: 表之间的关系，[仅保存在 ripgrip 中](tables#follow)。

语句 #statement
: 以分号结尾的一条 SQL 命令。

执行计划 #plan
: 数据库处理查询的顺序和方法。请参阅[执行计划](plans)。
