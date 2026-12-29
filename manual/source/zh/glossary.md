# 术语表
本手册和 ripgrip 中使用的词语。

DDL
: 创建表、视图等对象的 SQL，是数据定义语言（data definition language）的缩写。

MCP
: Model Context Protocol，AI 工具使用其他程序的方式。见 [MCP 服务器](mcp)。

Schema #schema
: 数据库中一组有名称的表。在 MySQL 中，Schema 就是数据库。

参数 #parameter
: 查询中的空位，例如 `:name`，[运行时](console#parameters)由 ripgrip 询问具体的值。

待写入的更改 #pending-changes
: 在表中做过、但还没有[写入](editing#submit)的更改。

方言 #dialect
: 某种数据库使用的 SQL。ripgrip 根据数据源来选择。

会话 #session
: 与服务器的一个连接，有自己的设置、临时表和事务。

控制台 #console
: 属于某个数据源、会自动保存的 SQL 文本。见[查询控制台](console)。

联合数据源 #joined-data-source
: 用[一条查询](data-sources#joined)读取其他多个数据源的数据源。

模板 #template
: 带有空位的 SQL 片段，通过[简称](editor#templates)插入。

事务 #transaction
: 一起生效或一起不生效的多条语句。

数据源 #data-source
: 保存下来的数据库连接。见[数据源](data-sources)。

锁 #lock
: 会话在表或行上持有的标记，防止其他会话同时更改。见[锁](status#locks)。

添加的文件夹 #attached-folder
: 显示在[文件列表](files#folders)面板中的本机文件夹。

写入 #submit
: 将所有待写入的更改保存到数据库。

虚拟外键 #virtual-foreign-key
: 两张表之间[只有 ripgrip 知道](tables#follow)的关联。

语句 #statement
: 一条完整的 SQL 命令，到分号为止。

执行计划 #plan
: 服务器为得到查询结果所执行的步骤。见[执行计划](plans)。
