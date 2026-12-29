# SQL 编辑器
编写 SQL 时的代码补全、检查和快捷键。编辑器了解数据库中的表，也了解服务器使用的 SQL 方言。

## 代码补全
key: editor.complete

输入时自动给出建议，{=enter} 或 {=tab} 采用。用方向键或 {=ctrl-n} 和 {=ctrl-p} 移动。

![输入 JOIN 之后的建议](completion)

除了名称和关键字，还会建议：

- 根据外键生成的完整 JOIN
- 别名加点号之后的所有列
- `INSERT INTO customers` 之后的一整行
- `USE` 之后的数据库

## 模板
menu: 代码 > 语句模板

输入 `sel` 并采用建议，得到 `SELECT * FROM`。{=tab} 跳到下一个空位。

![模板列表](templates)

要创建自己的模板，选中一段 SQL，然后在**代码**菜单中选择**保存为模板…**。空位写作 `${name}`，`${selected}` 是选中文本的位置。

有些模板写在名称后面，例如 `orders.from` 会变成 `SELECT * FROM orders`，`total.between` 会变成一个条件。

| 写在后面 | 模板 |
| --- | --- |
| 表 | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| 列 | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## 检查和修复
key: editor.changes editor.next-problem

波浪线表示有问题，例如不存在的名称、`= NULL`、没有 `WHERE` 的 `DELETE`，另外还有 35 种。{editor.changes} 列出可用的修改，{editor.next-problem} 跳到下一个问题。

![错误的名称，以及修改建议](editor-fixes)

没有问题的地方也可以用 {editor.changes}：把 `*` 展开为所有列，把子查询移到 `WITH` 中，或把一串 `OR` 改成 `IN`。

单项检查可以在**设置** > **SQL 检查**中关闭。**问题**面板列出当前标签页中的所有问题。

## 查看说明和跳转
key: editor.describe editor.definition

鼠标停在名称上，或按 {editor.describe}，可以看到它是什么：表有哪些列、列的类型、函数的参数。{editor.definition} 跳到它的定义。{editor.data} 打开表中的数据。

{editor.next-usage} 跳到同一名称的下一处。{editor.rename} 在整条语句中重命名别名、列或表，数据库本身不变。

## 格式化
menu: 代码 > 格式化 SQL
key: editor.format

```sql
select id,total from orders where status='paid' and total>100
```

变为

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![设置中的“SQL 格式”页](settings-format)

设置中有 19 个选项，更改时下方的示例会随之变化。

## 快速编辑

| | |
| --- | --- |
| {editor.duplicate} | 为当前行或选区创建副本 |
| {editor.delete-line} | 删除当前行 |
| {editor.move-line-up} {editor.move-line-down} | 移动当前行 |
| {editor.comment} | 注释这些行，或取消注释 |
| {editor.next-occurrence} | 选择下一个相同的词，得到多个光标 |
| {editor.columns} | 按列选择一块文本 |
| {editor.extend} {editor.shrink} | 扩大或缩小选区：词、条件、子句、语句 |
| {editor.surround} | 用 `coalesce( )`、`CASE` 等包围选区 |
| {paste-earlier} | 粘贴以前复制过的内容 |

## 长脚本

{editor.statements} 列出脚本中的所有语句，{editor.next-statement} 跳到下一条。单击行旁边的箭头可以折叠。`-- region` 和 `-- endregion` 之间的行会一起折叠。
