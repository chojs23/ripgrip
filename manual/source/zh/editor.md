# SQL 编辑器

## 代码补全
key: editor.complete

输入时会自动打开建议列表。使用方向键或 {=ctrl-n} 和 {=ctrl-p} 选择建议，然后按 {=enter} 或 {=tab} 插入。

![在 JOIN 之后显示的建议](completion)

除名称和关键字外，列表还包含以下内容：

- 根据外键生成的完整 JOIN
- 所有列（在别名和点号之后）
- 完整的一行（在 `INSERT INTO customers` 之后）
- 数据库名称（在 `USE` 之后）

## 模板
menu: 代码 > 语句模板

输入模板的名称可插入一段 SQL。例如，`sel` 会插入 `SELECT * FROM`。按 {=tab} 可移到下一个占位符。

![模板列表](templates)

如需创建模板，请选中一段 SQL，然后在**代码**菜单中选择**保存为模板**。占位符写作 `${name}`，`${selected}` 代表选中的文本。

有些模板写在名称之后。例如，`orders.from` 会变为 `SELECT * FROM orders`，`total.between` 会变为 `total` 的条件。

| 位置 | 模板 |
| --- | --- |
| 表名之后 | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| 列名之后 | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## 检查和修复
key: editor.changes editor.next-problem

ripgrip 会用下划线标出 SQL 中的问题，例如未知的名称、`= NULL` 以及没有 `WHERE` 的 `DELETE`。检查项共有 38 个。按 {editor.changes} 可查看修复方式，按 {editor.next-problem} 可转到下一个问题。

![错误的名称和修改建议](editor-fixes)

使用 {editor.changes} 还可以将 `*` 替换为所有列、将子查询移到 `WITH` 中，以及将多个 `OR` 条件合并为 `IN`。

在**设置** > **SQL 检查**中可以关闭单个检查项。**问题**面板列出当前标签页中的问题。

## 查看说明和跳转
key: editor.describe editor.definition

将鼠标悬停在名称上或按 {editor.describe}，可查看表的列、列的类型或函数的参数。按 {editor.definition} 可转到定义，按 {editor.data} 可打开表中的数据。

按 {editor.next-usage} 可转到该名称的下一处引用。按 {editor.rename} 可重命名语句中的别名、列或表，此操作不会更改数据库。

## 格式化 SQL
menu: 代码 > 格式化 SQL
key: editor.format

此命令用于格式化选中的语句。如果没有选中内容，则格式化全部文本。

```sql
select id,total from orders where status='paid' and total>100
```

格式化后的结果：

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![设置中的“SQL 格式”页](settings-format)

在**设置** > **SQL 格式**中可以更改格式。该页提供 19 个选项，并用示例显示选项的效果。

## 编辑快捷键

| | |
| --- | --- |
| {editor.duplicate} | 向下复制当前行或选区 |
| {editor.delete-line} | 删除当前行 |
| {editor.move-line-up} {editor.move-line-down} | 上移或下移当前行 |
| {editor.comment} | 注释行或取消注释 |
| {editor.next-occurrence} | 将该词的下一个匹配项添加到选区 |
| {editor.columns} | 列选择 |
| {editor.extend} {editor.shrink} | 扩大或缩小选区 |
| {editor.surround} | 包围选区，例如使用 `coalesce( )` 或 `CASE` |
| {paste-earlier} | 从剪贴历史粘贴 |

## 长脚本

按 {editor.statements} 可列出脚本中的语句，按 {editor.next-statement} 可转到下一条语句。单击行旁边的箭头可折叠语句。`-- region` 与 `-- endregion` 之间的行可以一起折叠。
