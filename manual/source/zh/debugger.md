# 调试器
逐步运行 PL/pgSQL 函数，并查看其中的变量。

## 首次使用之前
for: PostgreSQL

服务器需要扩展 `pldbgapi`，创建它通常需要超级用户权限：

```sql
CREATE EXTENSION pldbgapi;
```

很多安装包自带这个扩展，但大多数云数据库没有。

## 调试例程
where: 右键单击例程 > 调试
key: debug.resume

1. 单击行号旁边设置断点。
2. 检查调用例程的 SQL，并填写参数。对于触发器，写一条会触发它的语句。
3. 按 {debug.resume}。

运行到第一个断点时停下。下方显示变量和调用堆栈，变量的值可以修改。

| | |
| --- | --- |
| {debug.over} | 下一行 |
| {debug.into} | 进入这一行调用的例程 |
| {debug.out} | 跳出当前例程 |
| {debug.caret} | 运行到光标处 |
| {debug.resume} | 运行到下一个断点 |
| {debug.stop} | 停止 |

勾选**结束时撤销更改**后，例程写入的所有内容都会回滚。

: 不显示 record 类型的变量。自带 `COMMIT` 的存储过程不能与撤销一起使用。
