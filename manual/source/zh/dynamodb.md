# DynamoDB

## 连接

选择 AWS 配置文件和区域，或输入访问密钥。对于 DynamoDB Local，请输入端点 `http://localhost:8000`。

## 项

编辑项的方式与编辑[表](editing)中的行相同。单击**新建属性**可添加属性。如需移除属性，请清空其单元格。

: 一次最多可写入 100 项。键属性不能更改。

## 控制台

控制台使用 PartiQL。

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

如果条件中不包含表或索引的键，DynamoDB 会读取整张表。AWS 按读取的全部数据计费。

表的大小、索引和容量显示在[服务器状态](status)中。
