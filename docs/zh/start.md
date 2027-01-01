# 快速入门

## 安装

| 系统 | 下载 | |
| --- | --- | --- |
| macOS | [Apple 芯片](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-macos-arm64.dmg)、[Intel](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-macos-x86_64.dmg) | 打开文件，将 ripgrip 拖到“应用程序”文件夹 |
| Windows | [.exe](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-windows-x64-setup.exe), [.zip](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-windows-x64.zip) | 运行安装程序，或解压 .zip 文件后运行 `ripgrip.exe` |
| Linux | [.deb](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-linux-x86_64.deb)、[.AppImage](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-linux-x86_64.AppImage) | 安装软件包，或为 AppImage 文件添加可执行权限后运行 |

在 macOS 上，也可以使用 [Homebrew](https://brew.sh) 安装：

```
brew install --cask chojs23/tap/ripgrip
```

ripgrip 未经 Apple 公证。通过 Homebrew 安装时会移除应用的隔离属性，因此不会显示下述安全警告。

首次打开 ripgrip 时，macOS 和 Windows 会显示安全警告。请按以下步骤打开：

- macOS：在“系统设置”>“隐私与安全”中，点击“仍要打开”。
- Windows：点击“更多信息”，然后点击“仍要运行”。

要从源代码构建 ripgrip，请先安装 [rustup](https://rustup.rs)，然后在源代码文件夹中运行以下命令：

```
cargo run --release
```

## 连接数据库
menu: 文件 > 数据源
key: sources

要连接数据库，需要将其连接信息添加为数据源。

1. 单击**新建数据源**。
2. 选择数据库类型。
3. 输入主机、用户和密码。如果有连接 URL，也可以将其粘贴到 **URL** 中。
4. 单击**测试连接**。
5. 单击**确定**。

SQLite 和 DuckDB 文件无需添加数据源即可打开。将文件拖到窗口中，或者用 ripgrip 打开该文件。

: 有关 SSH、TLS 和其他连接选项的信息，请参阅[数据源](data-sources)。

## 打开表

在资源管理器中展开数据源，然后双击表，即可查看其中的数据。

- 要对数据排序，请单击列名。
- 要编辑某个值，请双击对应的单元格。更改在[写入](editing#submit)之后才会保存到数据库中。

## 运行查询
menu: 运行 > 执行或写入
key: run

1. 按 {console.new} 打开控制台。
2. 输入查询。
3. 按 {run}。

光标处的查询随即运行，结果显示在控制台下方。

![控制台中的查询及其结果](overview)

## 查找表和命令
key: go-to commands

要查找表、列、控制台或文件，请按 {go-to}，然后输入名称的一部分。要查找命令或设置，请按 {commands}。
