# 表和 Schema

## 修改表
where: 右键单击表 > 修改表
key: explorer.modify

列、索引和外键分别在不同的标签页中更改。底部显示更改对应的 SQL。如需创建表，请右键单击 Schema 并选择**新建表**，此时会打开相同的对话框。

![新列，以及添加该列的语句](modify-table)

SQLite 不能更改现有表的某些部分。在这种情况下，ripgrip 会新建一张表，复制所有行，然后替换原来的表。

## 重命名、清空和删除
key: explorer.rename explorer.drop

运行之前，ripgrip 会显示 SQL 并要求确认。如需删除多个对象，请先选中所有对象。ripgrip 会按外键要求的顺序删除。

## 视图和例程

**在控制台中新建视图**会打开一个控制台，其中包含创建视图的语句。**在控制台中调用**会生成调用例程的语句，运行该语句时 ripgrip 会询问参数。

如需更改视图或例程，请按 {explorer.ddl} 打开其 DDL，选择**将 DDL 发送到控制台**，然后编辑并运行语句。

## 更改大表

如果更改会阻塞其他用户，ripgrip 会在运行前显示[警告](safe-changes#risky)。
