# DynamoDB

## 连接

选择 AWS 配置文件和区域，或输入访问密钥。使用 DynamoDB Local 时，输入端点 `http://localhost:8000`。

## 项

编辑项的方法与编辑[表](editing)中的行相同。单击**新建属性**添加属性。要移除属性，清空它的单元格。

: 一次最多写入 100 项。键属性不能更改。

## 控制台

控制台使用 PartiQL。

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

如果条件中没有表或索引的键，DynamoDB 会读取整张表。AWS 对读取的全部数据收费。

[服务器状态](status)显示表的大小、索引和容量。
