# 快速上手
从空窗口到第一个查询结果。

## 安装

| 系统 | 文件 | |
| --- | --- | --- |
| macOS | `.dmg` | 打开后将 ripgrip 拖到“应用程序”文件夹 |
| Windows | `setup.exe` | 直接运行 |
| Linux | `.deb` 或 `.AppImage` | 安装软件包，或为 AppImage 加上可执行权限后启动 |

装有 [rustup](https://rustup.rs) 的话，也可以自行编译：

```
cargo run --release
```

## 连接数据库
menu: 文件 > 数据源
key: sources

1. 单击**新建数据源**。
2. 选择数据库类型，填写主机、用户和密码，或者直接粘贴完整的 URL。
3. 单击**测试连接**。成功时显示服务器版本，失败时显示原因。
4. 单击**确定**。

SQLite 文件不需要事先建立数据源，拖到窗口上或用 ripgrip 打开即可。

: SSH、TLS 和其他选项见[数据源](data-sources)。

## 查看表

在左侧的资源管理器中展开数据源，双击一张表。单击列名排序，单击单元格选中，双击单元格修改。在[写入](editing#submit)之前，数据库不会有任何变化。

## 运行查询
menu: 运行 > 执行或写入
key: run

按 {console.new} 打开控制台，输入查询，然后按 {run}。

```sql
> SELECT city, count(*)
> FROM customers
> GROUP BY city;|>

SELECT * FROM orders;
```

绿框标出将要运行的内容，也就是光标处的语句。结果在下方打开。

## 查找
key: go-to commands

按 {go-to}，输入名称的一部分，就能找到表、列、控制台和文件。{commands} 用来查找命令和设置，并显示对应的快捷键。
