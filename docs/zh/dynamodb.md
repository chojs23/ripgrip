# DynamoDB

## 连接

选择 AWS 配置文件和区域，或者输入访问密钥。要连接到 DynamoDB Local，请输入 `http://localhost:8000` 作为端点。

## 项

项的编辑方法与[表](editing)中的行相同。要添加属性，请单击**新建属性**。要移除属性，请清空对应的单元格。

: 一次最多可以写入 100 项。键属性无法更改。

## 控制台

控制台中的查询使用 PartiQL 编写。

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

如果条件中不包含表或索引的键，DynamoDB 会读取整张表。在这种情况下，AWS 会对读取的所有数据收费。

可以在[服务器状态](status)中查看表的大小、索引和容量。
