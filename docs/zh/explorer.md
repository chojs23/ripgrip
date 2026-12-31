# 数据库资源管理器

资源管理器以树形结构显示数据源中的表、列、键、索引、触发器、例程和其他对象。

![资源管理器中的表及其列](explorer)

## 打开对象
key: explorer

要查看表中的数据，请双击该表或按 {=enter}。要在当前标签页旁边打开表，请按 {=shift-enter}。要查看创建该表的 SQL（DDL），请按 {explorer.ddl}。

右键单击表，可以查看适用于该表的其他命令。

![表的右键菜单](table-menu)

使用**生成语句**可以创建包含所有列的 `SELECT`、`INSERT` 或 `UPDATE` 语句。如果将表或列拖到控制台中，则会插入其名称。要复制包含 Schema 的表名，请按 {explorer.copy-full-name}。

## 筛选
key: explorer.filter

按 {explorer.filter}，然后输入名称的一部分，或只输入其中的几个字母。例如，输入 `cstm` 可以找到 `customers`。

![用 cust 筛选的结果](explorer-filter)

也可以不筛选树而直接查找某一项。单击树，然后输入名称，即可选中下一个匹配的项。

## 选择数据库和 Schema
where: 右键单击 > 选择 Schema

单击数据库名称旁边的数字，然后选择要显示的 Schema。

![数据库的 Schema 列表](schemas)

`pg_catalog`、`mysql` 和 `sys` 等系统 Schema 默认隐藏。如果需要使用，请在列表中选中它们。

要按名称选择，请在数据源的[选项](data-sources#options)页面的 **Schema** 中输入模式，例如 `app_*, public`。

隐藏的 Schema 不会加载，因此其中的表不会出现在[转到](search#go-to)中。只有在使用该 Schema 的控制台中，代码补全才会包含它们。

## 显示选项

单击眼睛按钮，可以更改以下选项：

- 按文件夹显示表和列
- 显示空文件夹
- 显示类型和注释
- 按名称排列各列

## 刷新
key: reload

首次连接数据库时会加载其结构。在 ripgrip 中更改结构后，资源管理器也会随之更新。如果结构是在其他程序中更改的，请单击资源管理器，然后按 {reload} 刷新。如果只刷新一个 Schema 或表，请右键单击它，然后选择**刷新**。

如果 Schema 旁边显示**仅名称**，则按表逐个加载列。要加载全部列，请右键单击该 Schema，然后选择**加载所有列**。
