# MongoDB
集合的显示方式与表相同，控制台接受 Mongo shell 的调用。

## 集合

文档上方的两个输入框对应 `find` 和 `sort`，语法也相同。编辑单元格、添加和移除字段，以及写入，都与[表](editing)一样。含有对象或列表的单元格在值面板中打开。

![使用了筛选和排序的集合](mongodb)

: 没有副本集时，MongoDB 不支持事务，更改会逐项保存。

## 控制台

一次运行一条调用链，例如 `db.orders.find({status: "new"}).sort({total: -1})`。也可以使用 `show collections`、`use store` 等常用命令。它不是 JavaScript 控制台，没有变量和循环。

![一次聚合及其结果](mongodb-console)

## 导入和导出

JSON 文件的格式与 `mongoexport` 相同，因此日期和 ID 的类型不会丢失。
