# MongoDB

## 集合

集合以表的形式显示。可以在顶部的两个输入框中输入条件和排序方式，语法与 `find` 和 `sort` 相同。

可以编辑单元格，以及添加和移除字段。写入更改的方法与[表](editing)相同。对象和数组会在值面板中打开。

![设置了筛选条件和排序方式的集合](mongodb)

: MongoDB 只有在副本集上才支持事务。在其他服务器上，更改会逐项保存。

## 控制台

可以在控制台中运行 Mongo shell 命令，例如：

- `db.orders.find({status: "new"}).sort({total: -1})`
- `show collections`
- `use store`

不支持 JavaScript 变量和循环。

![聚合查询及其结果](mongodb-console)

## 副本集和登录方式

要连接到副本集，请在**主机**中输入各服务器，并用逗号分隔。数据从主服务器读取。要从其他服务器读取，请在**读取自**中选择。

要使用客户端证书、LDAP、Kerberos、AWS IAM 或浏览器登录 (OIDC) 代替密码，请在**登录方式**中选择。

## 导入和导出

JSON 文件使用与 `mongoexport` 相同的格式，因此日期和 ID 的类型保持不变。
