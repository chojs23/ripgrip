# 调试器

在调试器中可以逐行运行 PL/pgSQL 函数、存储过程和触发器，并检查其中的变量。

## 前提条件
for: PostgreSQL

服务器需要 `pldbgapi` 扩展。在大多数服务器上，安装它需要超级用户权限。

```sql
CREATE EXTENSION pldbgapi;
```

大多数 PostgreSQL 安装程序自带此扩展。大多数云数据库不支持它。

## 调试例程
where: 右键单击例程 > 调试
key: debug.resume

1. 单击行号旁边的位置，设置断点。
2. 检查调用例程的 SQL，填写参数。对于触发器，输入一条会触发它的语句。
3. 按 {debug.resume}。

例程在第一个断点处暂停。下方是变量和调用堆栈，变量的值可以更改。

| | |
| --- | --- |
| {debug.over} | 转到下一行 |
| {debug.into} | 进入调用的例程 |
| {debug.out} | 跳出例程 |
| {debug.caret} | 运行到光标处 |
| {debug.resume} | 运行到下一个断点 |
| {debug.stop} | 停止 |

如果勾选**结束时撤销更改**，ripgrip 会回滚例程所做的全部更改。

: 调试器不显示 record 类型的变量。使用撤销选项时，不能运行包含 `COMMIT` 的存储过程。
