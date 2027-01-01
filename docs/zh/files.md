# 文件

## 打开和保存文件
menu: 文件 > 打开 SQL 文件
key: file.open file.save

可以打开 SQL 文件，并像在控制台中一样编辑和运行。也可以将文件拖到窗口中，或者从终端或文件管理器中打开文件。请在编辑器右下角选择用于运行该文件的数据源。

如果其他程序更改了文件，文件会自动重新加载。如果在 ripgrip 中也更改了该文件，则可以选择保留哪个版本。

文件的编码和换行符显示在状态栏中。单击即可更改。

## 文件夹
menu: 文件 > 添加文件夹

添加包含 SQL 文件的文件夹后，该文件夹会显示在**文件列表**面板中。在该面板中可以新建、重命名和删除文件。

要让文件夹中的 SQL 文件始终在同一数据源上运行，请右键单击该文件夹并选择**数据源**。也可以为单个文件指定数据源。

## 查询数据文件
menu: 文件 > 查询数据文件

无需导入数据库，即可使用 SQL 查询 Parquet、CSV 和 JSON 文件。选择文件，或者在**文件列表**面板中右键单击文件并选择**使用 SQL 查询**。也可以将 Parquet 文件拖到窗口中。

![对 Parquet 文件的查询](data-files)

文件由 [DuckDB](databases#duckdb) 读取。在查询中，在表的位置输入文件路径。可以用 `*` 代表名称中的任意部分，例如 `'/data/sales-*.parquet'`。

## 将 CSV 文件作为表格编辑

可以将 CSV 文件作为表格编辑。打开文件，然后单击**作为表格编辑**。编辑单元格或添加、删除行之后，按 {file.save} 保存文件。

: 所有行的字段数必须相同。文件大小上限为 100 MB。

## 历史版本
menu: 编辑 > 历史版本

可以恢复控制台和文件的历史版本。历史版本会保留 30 天，每分钟最多保存一个版本。可以将历史版本与当前文本进行对比，然后恢复其中几行或全部文本。

要恢复已删除的文件，请新建一个同名的空文件，然后打开其历史版本。

## 命令行

可以在终端中打开、对比和合并文件，检查和格式化 SQL，以及管理数据源。

```
ripgrip report.sql --line 20
ripgrip diff old.sql new.sql
ripgrip merge ours.sql theirs.sql base.sql merged.sql
ripgrip inspect queries/
ripgrip format report.sql
ripgrip sources
```

要查看所有命令和选项，请输入 `ripgrip --help`。

在 macOS 上，请先创建指向该程序的链接：

```
sudo ln -s /Applications/ripgrip.app/Contents/MacOS/ripgrip /usr/local/bin/ripgrip
```

要将 ripgrip 用作 Git 的编辑器，请输入以下命令：

```
git config --global core.editor "ripgrip --wait"
```

要在 ripgrip 中解决 Git 的合并冲突，请输入以下命令，然后使用 `git mergetool -t ripgrip`。

```
git config --global mergetool.ripgrip.cmd 'ripgrip merge "$LOCAL" "$REMOTE" "$BASE" "$MERGED"'
git config --global mergetool.ripgrip.trustExitCode true
```
