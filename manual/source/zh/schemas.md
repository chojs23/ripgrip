# 表和 Schema

## 修改表
where: 右键单击表 > 修改表
key: explorer.modify

对话框中有列、索引和外键的标签页，底部显示更改对应的 SQL。要创建表，右键单击 Schema，选择**新建表**，打开的是同一个对话框。

![新列，以及添加该列的语句](modify-table)

SQLite 不能更改现有表的某些部分。遇到这种更改时，ripgrip 会新建一张表，复制行，再替换原来的表。

## 重命名、清空和删除
key: explorer.rename explorer.drop

运行之前，ripgrip 会显示 SQL 并询问。要删除多个对象，先将它们全部选中，ripgrip 会按外键要求的顺序删除。

## 视图和例程

**在控制台中新建视图**打开一个控制台，其中有创建视图的语句。**在控制台中调用**生成调用例程的语句，运行时 ripgrip 会询问参数。

要更改视图或例程，按 {explorer.ddl} 打开它的 DDL，选择**将 DDL 发送到控制台**，然后编辑并运行语句。

## 更改大表

如果某项更改会阻塞其他用户，ripgrip 在运行前显示[警告](safe-changes#risky)。
