# 数据库资源管理器
左侧的树列出所有数据库，以及其中的表、列、键、索引和例程。

![资源管理器中的一张表和它的列](explorer)

## 打开
key: explorer

双击表，或按 {=enter}，打开表中的数据。{=shift-enter} 在当前标签页旁边打开。{explorer.ddl} 显示创建该表的 SQL。

其他操作都在右键菜单中，菜单里也标有快捷键。

![表的右键菜单](table-menu)

**生成语句**给出已填好所有列的 `SELECT`、`INSERT` 或 `UPDATE`。表和列也可以直接拖到控制台中。选中多个再拖，得到的是一个列表。

## 筛选
key: explorer.filter

{explorer.filter} 跳到筛选框。树中只留下匹配的内容，匹配的字母会高亮。

![用 cust 筛选](explorer-filter)

焦点在树中时也可以直接输入，但这只会跳到下一个匹配的行。

## 选择数据库和 Schema
where: 右键单击 > 选择 Schema

数据库旁边标出显示了几个 Schema，例如“3/6”。单击它打开列表。`pg_catalog`、`mysql`、`sys` 等系统 Schema 也在其中，但默认没有勾选。

![一个数据库的 Schema 列表](schemas)

在这里隐藏的内容，在[转到](search#go-to)中也不会出现，但代码补全仍然认识它们。

## 显示选项

顶部的眼睛按钮控制树的外观：表和列是否放进文件夹、是否显示空文件夹、类型和注释，以及列是否按名称排列。

## 刷新
key: reload

ripgrip 只读取一次结构，自己做的更改会随之更新。如果别人改了结构，先单击资源管理器，再按 {reload}。
