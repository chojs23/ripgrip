# 快速入门

## 安装

| 系统 | 文件 | |
| --- | --- | --- |
| macOS | `.dmg` | 打开文件，将 ripgrip 拖到“应用程序”文件夹 |
| Windows | `setup.exe` | 运行安装程序 |
| Linux | `.deb` 或 `.AppImage` | 安装软件包，或为 AppImage 文件添加可执行权限后运行 |

如需自行编译 ripgrip，请安装 [rustup](https://rustup.rs)，然后在源代码文件夹中运行以下命令：

```
cargo run --release
```

## 连接数据库
menu: 文件 > 数据源
key: sources

1. 单击**新建数据源**。
2. 选择数据库类型，输入主机、用户和密码。也可以粘贴连接 URL。
3. 单击**测试连接**。连接成功时显示服务器版本，连接失败时显示错误信息。
4. 单击**确定**。

如需打开 SQLite 文件，将其拖到窗口中或用 ripgrip 打开即可，无需事先添加数据源。

: 有关 SSH、TLS 和其他选项，请参阅[数据源](data-sources)。

## 打开表

在资源管理器中展开数据源，然后双击表。单击列名可按该列对行排序。双击单元格可编辑其中的值，编辑的内容在[写入](editing#submit)后才会保存到数据库。

## 运行查询
menu: 运行 > 执行或写入
key: run

按 {console.new} 打开控制台，输入查询，然后按 {run}。ripgrip 会运行光标处的语句，并在控制台下方显示结果。

![控制台中的查询及其结果](overview)

## 查找表和命令
key: go-to commands

按 {go-to} 并输入名称的一部分，可以查找表、列、控制台和文件。按 {commands} 可以查找命令和设置。
