# 数据库资源管理器

资源管理器以树形结构显示每个数据源中的表、列、键、索引和例程。

![资源管理器中的表及其列](explorer)

## 打开对象
key: explorer

双击表或按 {=enter} 可打开表中的数据。按 {=shift-enter} 可在当前标签页旁边打开，按 {explorer.ddl} 可查看创建该表的 SQL。

其他命令都在右键菜单中。

![表的右键菜单](table-menu)

**生成语句**用于创建包含所有列的 `SELECT`、`INSERT` 或 `UPDATE` 语句。将表和列拖到控制台中，可插入它们的名称。

## 筛选
key: explorer.filter

按 {explorer.filter} 并输入名称的一部分，树中将只显示匹配的项。

![用 cust 筛选的结果](explorer-filter)

焦点在树中时，直接输入文字会选中下一个匹配的项，但不会筛选树。

## 选择数据库和 Schema
where: 右键单击 > 选择 Schema

数据库旁边的数字表示其中显示的 Schema 数量，例如“3/6”。单击该数字可选择要显示的 Schema。`pg_catalog`、`mysql`、`sys` 等系统 Schema 也在列表中，但默认不显示。

![数据库的 Schema 列表](schemas)

未显示的 Schema 也不会出现在[转到](search#go-to)中，但代码补全仍会包含这些 Schema。

## 显示选项

单击眼睛按钮，可以显示或隐藏表和列的文件夹、空文件夹、类型和注释，也可以按名称对列排序。

## 刷新
key: reload

ripgrip 只加载一次结构，之后在 ripgrip 中进行更改时会自动更新。如需加载在其他位置所做的更改，请单击资源管理器，然后按 {reload}。
