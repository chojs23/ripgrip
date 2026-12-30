# MongoDB

## 集合

集合以表的形式打开。在上方的两个输入框中输入筛选条件和排序方式，语法与 `find` 和 `sort` 相同。编辑单元格、添加和移除字段以及写入更改的方法与[表](editing)相同。对象和数组在值面板中打开。

![设置了筛选条件和排序方式的集合](mongodb)

: MongoDB 只在副本集上支持事务。在其他服务器上，ripgrip 逐项保存更改。

## 控制台

可以运行 `db.orders.find({status: "new"}).sort({total: -1})` 这样的 Mongo shell 调用，以及 `show collections` 和 `use store` 等命令。ripgrip 不支持 JavaScript 变量和循环。

![聚合查询及其结果](mongodb-console)

## 导入和导出

JSON 文件使用 `mongoexport` 的格式，因此日期和 ID 的类型保持不变。
