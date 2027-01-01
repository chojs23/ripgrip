# Files

## Open and save #open
menu: File > Open SQL File
key: file.open file.save

You can open SQL files, and edit and run them like a console. You can also drag a file onto the window, or open it from a terminal or file manager. Select the data source to run the file on at the bottom right of the editor.

If another program changes the file, it is reloaded automatically. If you have also changed the file in ripgrip, you can choose which version to keep.

The encoding and the line endings of the file are displayed in the status bar. Click them to change them.

## Folders
menu: File > Attach Folder

If you attach a folder with SQL files, it is displayed in the **Files** panel. You can create, rename and delete files in the panel.

To always run the SQL files of a folder on the same data source, right-click the folder and select **Data Source**. You can also select a data source for a single file.

## Query data files #data-files
menu: File > Query Data Files

You can query Parquet, CSV and JSON files with SQL, without importing them into a database. Select the files, or right-click a file in the **Files** panel and select **Query with SQL**. You can also drag a Parquet file onto the window.

![A query over a Parquet file](data-files)

The files are read with [DuckDB](databases#duckdb). In the query, enter the path of a file in place of a table. `*` stands for any part of a name, for example `'/data/sales-*.parquet'`.

## CSV files as tables #csv

You can edit a CSV file as a table. Open the file and click **Edit as Table**. After you have edited cells or added and deleted rows, press {file.save} to save the file.

: All lines need to have the same number of fields. The file can be up to 100 MB in size.

## Earlier versions #versions
menu: Edit > Earlier Versions

You can restore earlier versions of consoles and files. They are kept for 30 days, and at most one version is saved per minute. Compare an earlier version with the current text and restore single lines or the whole text.

To restore a deleted file, create an empty file with the same name and open its earlier versions.

## Command line #command-line

You can open, compare and merge files, inspect and format SQL, and manage data sources from a terminal.

```
ripgrip report.sql --line 20
ripgrip diff old.sql new.sql
ripgrip merge ours.sql theirs.sql base.sql merged.sql
ripgrip inspect queries/
ripgrip format report.sql
ripgrip sources
```

To view all commands and options, enter `ripgrip --help`.

On macOS, create a link to the program first:

```
sudo ln -s /Applications/ripgrip.app/Contents/MacOS/ripgrip /usr/local/bin/ripgrip
```

To use ripgrip as the editor of Git, enter the following command:

```
git config --global core.editor "ripgrip --wait"
```

To resolve merge conflicts of Git in ripgrip, enter the following commands. Then use `git mergetool -t ripgrip`.

```
git config --global mergetool.ripgrip.cmd 'ripgrip merge "$LOCAL" "$REMOTE" "$BASE" "$MERGED"'
git config --global mergetool.ripgrip.trustExitCode true
```
