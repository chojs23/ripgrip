# 确认和撤销更改

## 只读和更改前询问
where: 数据源 > 选项

**只读**阻止一切更改。**更改前询问**先显示每项更改，确认后才运行。按 {=enter} 不会运行更改。

![运行 UPDATE 之前的确认对话框](ask)

建议为生产数据库启用其中一个选项。

## 风险语句警告
menu: ripgrip > 设置

无论数据源如何设置，ripgrip 在运行以下语句之前都会询问：

- 没有 `WHERE` 的 `UPDATE` 和 `DELETE`
- 删除数据的语句，例如 `DROP` 和 `TRUNCATE`
- 会锁定大表的结构更改

![删除表之前的确认对话框](risk)

将鼠标悬停在 **?** 上，查看详细信息和替代方法，例如 `CREATE INDEX CONCURRENTLY`。要关闭警告，在设置中取消勾选**有风险的结构更改前询问**。

: 锁定警告适用于 PostgreSQL、MySQL 和 SQL Server。对于其他数据库，ripgrip 只警告数据丢失。运行整个 `.sql` 文件时没有警告。

## 撤销已执行的更改
menu: 运行 > 撤销已执行的更改
for: PostgreSQL、CockroachDB、MySQL、MariaDB、SQL Server、SQLite

ripgrip 将 `UPDATE` 或 `DELETE` 语句的旧行保留 7 天。在列表中选择语句，检查其中的行，然后撤销更改。

![一条 UPDATE 语句更改的三行，撤销后将恢复原来的城市](undo)

对于在此之后又改过的行，只有勾选对应的选项，ripgrip 才会恢复。

: 可以撤销在有主键的表上运行的单条语句，最多 10,000 行或 32 MB。`TRUNCATE`、`DROP` 和通过外键删除的行无法撤销。如果 ripgrip 未能保留旧行，输出中会有一条消息。

ripgrip 将旧行保存在本机的文件中，只有当前用户可以读取。在设置中取消勾选**保留旧行以便撤销**后，ripgrip 会删除这些旧行。
