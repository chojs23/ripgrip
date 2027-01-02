# SQL 编辑器

## 代码补全
key: editor.complete

输入时会显示建议。使用方向键或 {=ctrl-n} 和 {=ctrl-p} 选择一项，然后按 {=enter} 或 {=tab} 插入。

![在 JOIN 之后显示的建议](completion)

除了表名、列名和关键字，还可以补全以下内容：

- 根据外键生成的完整 JOIN 子句
- 在别名和点号之后：所有列
- 在 `INSERT INTO customers` 之后：一行的所有值
- 在 `SELECT` 或 `GROUP BY` 之后：一次插入所有列
- 在 `USE` 之后：数据库名称
- 在 `::` 之后以及新列中：数据类型

可以在**设置** > **SQL 编辑器**中更改代码补全，例如为表名添加别名，或仅显示当前 Schema 中的名称。

字符串中的 SQL（例如 `EXECUTE` 或 `PREPARE … FROM` 之后的字符串）同样支持语法高亮和补全。对于其他字符串，请在其前面输入 `/* language=SQL */`。

## 模板
menu: 代码 > 语句模板

使用模板时，只需输入简短的名称，即可插入常用的 SQL。例如，输入 `sel` 并从列表中选择该模板，就会插入 `SELECT * FROM`。如果模板包含占位符，按 {=tab} 可以移到下一个占位符。

![模板列表](templates)

也可以创建自己的模板。

1. 选中要用作模板的 SQL。
2. 在**代码**菜单中选择**保存为模板**。
3. 按 `${name}` 的格式编写占位符。使用模板时，`${selected}` 会替换为当时选中的文本。

有些模板需要在表名或列名后输入，中间用点号分隔。例如，`orders.from` 会替换为 `SELECT * FROM orders`，`total.between` 会替换为针对 `total` 列的条件。

| 位置 | 模板 |
| --- | --- |
| 表名之后 | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| 列名之后 | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## 检查和修复
key: editor.changes editor.next-problem

SQL 中的问题会以下划线标出，例如不存在的名称、`= NULL`，以及没有 `WHERE` 的 `DELETE`。

- 要查看可用的修复方式，请按 {editor.changes}。
- 要转到下一个问题，请按 {editor.next-problem}。

![错误的名称和修改建议](editor-fixes)

即使 SQL 没有问题，也可以按 {editor.changes} 进行改写，例如：

- 将 `*` 替换为所有列的名称
- 将子查询移到 `WITH` 中
- 将多个 `OR` 条件合并为 `IN`

可以在**设置** > **SQL 检查**中关闭单个检查项。当前标签页中的问题会列在**问题**面板中。

## 查看信息和跳转
key: editor.describe editor.definition

将鼠标悬停在名称上，可以查看表的列、列的类型或函数的参数。对于光标处的名称，可以使用以下快捷键：

- {editor.describe}：显示信息
- {editor.arguments}：显示函数的参数
- {editor.definition}：转到定义
- {editor.data}：打开表中的数据
- {editor.next-usage}：转到该名称的下一处引用
- {editor.usages}：在所有控制台和文件中查找该名称
- {editor.rename}：重命名

重命名会更改语句中某个别名、列或表的所有引用，数据库中的名称不会改变。

## 格式化 SQL
menu: 代码 > 格式化 SQL
key: editor.format

格式化可以统一 SQL 的换行和缩进。如果选中了语句，则只格式化选中的部分，否则会格式化全部文本。

```sql
select id,total from orders where status='paid' and total>100
```

以上 SQL 格式化后如下所示：

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![设置中的“SQL 格式”页](settings-format)

可以在**设置** > **SQL 格式**中更改格式。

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
| {paste-earlier} | 粘贴之前复制过的文本 |

## 宏
menu: 编辑 > 宏

可以录制编辑器中的按键并重复播放。

1. 选择 **宏** > **开始或停止录制宏**。
2. 用键盘编辑文本。
3. 点击状态栏中的**正在录制宏**，如需保存宏，请输入名称。

要重复刚录制的宏，请选择**播放上一个宏**。已保存的宏可通过**播放宏…**选择。

## Vim 模式

要在编辑器中使用 Vim 按键，请在**设置** > **SQL 编辑器**中勾选 **Vim 模式**。当前模式显示在状态栏中。

| | |
| --- | --- |
| `is` `as` | 光标处的 SQL 语句，例如 `dis` 或 `yas` |
| `gc` | 注释或取消注释，单行使用 `gcc` |
| `gd` | 转到定义 |
| `/` `?` | 向下或向上搜索 |
| `:s` `:%s` | 在当前行或全文中替换 |
| `:w` `:q` `:wq` | 保存、关闭、保存并关闭标签页 |

在 Windows 和 Linux 的普通模式和可视模式下，`Ctrl+B`、`Ctrl+D`、`Ctrl+F`、`Ctrl+R`、`Ctrl+U` 和 `Ctrl+V` 是 Vim 按键。

## 长脚本

如果脚本包含很多语句，可以按 {editor.statements} 打开语句列表。要转到下一条语句，请按 {editor.next-statement}。

要折叠语句，请单击行旁边的箭头。`-- region` 与 `-- endregion` 之间的行可以一起折叠。
