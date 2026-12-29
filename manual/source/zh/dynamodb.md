# DynamoDB
表和项，以及控制台中的 PartiQL。

## 连接

选择 AWS 配置文件和区域，或输入访问密钥。DynamoDB Local 的端点是 `http://localhost:8000`。

## 项

项的编辑方式与[表](editing)中的行相同。**新建属性…**用来添加属性，把单元格设为空则移除属性。

: 一次最多写入 100 项。键的属性不能更改。

## 控制台

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

如果条件中没有表的键或索引，DynamoDB 会读取整张表，并按此计费。

[状态](status)中显示各张表的大小、索引和容量。
