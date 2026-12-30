# 术语表

DDL
: 数据定义语言（data definition language），即用于创建表、视图和其他对象的 SQL。

MCP
: Model Context Protocol，AI 工具访问其他程序时使用的协议。见 [MCP 服务器](mcp)。

Schema #schema
: 数据库中表的命名分组。在 MySQL 中，Schema 与数据库相同。

参数 #parameter
: 查询中的占位符，例如 `:name`。[运行查询时](console#parameters)输入参数值。

待写入的更改 #pending-changes
: 表中尚未[写入](editing#submit)的更改。

方言 #dialect
: 数据库使用的 SQL 变体。ripgrip 根据数据源的类型选择方言。

会话 #session
: 与服务器的连接，有自己的设置、临时表和事务。

控制台 #console
: 属于某个数据源的已保存 SQL 文本。见[查询控制台](console)。

联合数据源 #joined-data-source
: 可以在一条查询中读取[多个其他数据源](data-sources#joined)的数据源。

模板 #template
: 带占位符的一段 SQL，用[模板的名称](editor#templates)插入。

事务 #transaction
: 一起提交或一起回滚的一组语句。

数据源 #data-source
: 已保存的数据库连接。见[数据源](data-sources)。

锁 #lock
: 防止其他会话同时更改表或行。见[锁](status#locks)。

添加的文件夹 #attached-folder
: 显示在[文件列表](files#folders)面板中的本机文件夹。

写入 #submit
: 将待写入的更改保存到数据库。

虚拟外键 #virtual-foreign-key
: 两张表之间的关联，[只存在于 ripgrip 中](tables#follow)。

语句 #statement
: 以分号结尾的一条完整 SQL 命令。

执行计划 #plan
: 服务器执行查询的步骤。见[执行计划](plans)。
