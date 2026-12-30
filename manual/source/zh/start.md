# 快速入门

## 安装

| 系统 | 文件 | |
| --- | --- | --- |
| macOS | `.dmg` | 打开文件，将 ripgrip 拖到“应用程序”文件夹 |
| Windows | `setup.exe` | 运行安装程序 |
| Linux | `.deb` 或 `.AppImage` | 安装软件包，或为 AppImage 文件添加可执行权限后运行 |

要自行编译 ripgrip，先安装 [rustup](https://rustup.rs)，再在源代码文件夹中运行以下命令：

```
cargo run --release
```

## 连接数据库
menu: 文件 > 数据源
key: sources

1. 单击**新建数据源**。
2. 选择数据库类型，输入主机、用户和密码，或者粘贴连接 URL。
3. 单击**测试连接**。ripgrip 会显示服务器版本，连接失败时显示错误信息。
4. 单击**确定**。

SQLite 文件不需要先添加数据源。将文件拖到窗口中，或用 ripgrip 打开文件。

: SSH、TLS 和其他选项的说明见[数据源](data-sources)。

## 打开表

在资源管理器中展开数据源，双击要打开的表。单击列名，行会按该列排序。双击单元格可以编辑其中的值，[写入](editing#submit)之后，ripgrip 才会将更改保存到数据库。

## 运行查询
menu: 运行 > 执行或写入
key: run

按 {console.new} 打开控制台，输入查询，然后按 {run}。ripgrip 运行光标处的语句，并在控制台下方显示结果。

![控制台中的查询及其结果](overview)

## 查找表和命令
key: go-to commands

按 {go-to}，输入名称的一部分，查找表、列、控制台或文件。要查找命令或设置，按 {commands}。
