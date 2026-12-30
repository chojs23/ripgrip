# 测试数据

where: 右键单击表 > 生成测试数据
for: PostgreSQL、CockroachDB、MySQL、MariaDB、SQL Server、SQLite

此命令用生成的行填充表，生成的数据符合列的类型和约束。

![表中各列的值](test-data)

ripgrip 根据列名选择值的种类，例如姓名、电子邮箱、城市或日期。每一列的种类和 NULL 值的百分比都可以更改。姓名可以是英文或韩文。

外键使用现有行中的值，因此先填充外键引用的表。唯一列中的值不会重复。

: 一个事务最多可以添加 1,000,000 行。如果 `CHECK` 约束或触发器拒绝了某一行，ripgrip 不会添加任何行。
