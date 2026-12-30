# 数据库资源管理器

资源管理器以树形结构显示每个数据源中的表、列、键、索引和例程。

![资源管理器中的表及其列](explorer)

## 打开对象
key: explorer

双击表或按 {=enter}，打开表中的数据。{=shift-enter} 在当前标签页旁边打开，{explorer.ddl} 显示创建该表的 SQL。

其他命令都在右键菜单中。

![表的右键菜单](table-menu)

**生成语句**创建包含所有列的 `SELECT`、`INSERT` 或 `UPDATE` 语句。也可以将表和列拖到控制台中，插入它们的名称。

## 筛选
key: explorer.filter

按 {explorer.filter}，输入名称的一部分。树中只显示匹配的项。

![用 cust 筛选的结果](explorer-filter)

焦点在树中时输入文字，会选中下一个匹配的项，但不会筛选树。

## 选择数据库和 Schema
where: 右键单击 > 选择 Schema

数据库旁边的数字（例如“3/6”）表示树中显示了多少个 Schema。单击数字，选择要显示的 Schema。`pg_catalog`、`mysql`、`sys` 等系统 Schema 也在列表中，但树中默认不显示。

![数据库的 Schema 列表](schemas)

[转到](search#go-to)不会查找未显示的 Schema，但代码补全仍包含它们。

## 显示选项

单击眼睛按钮，选择是否显示表和列的文件夹、空文件夹、类型和注释。也可以在这里让列按名称排序。

## 刷新
key: reload

ripgrip 只加载一次结构。在 ripgrip 中更改结构后，资源管理器会随之更新。要加载在其他位置所做的更改，先单击资源管理器，再按 {reload}。
