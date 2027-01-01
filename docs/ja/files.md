# ファイル

## ファイルの読み込みと保存
menu: ファイル > SQLファイルを開く
key: file.open file.save

SQLファイルを開いて、コンソールと同じように編集や実行ができます。ファイルをウィンドウにドラッグしたり、ターミナルやファイルマネージャーから開いたりすることもできます。ファイルを実行するデータソースは、エディターの右下で選択します。

ほかのプログラムでファイルが変更されると、自動的に再読み込みされます。ripgripでもファイルを変更していた場合は、どちらの内容を残すかを選択できます。

ファイルの文字コードと改行コードは、ステータスバーに表示されます。変更するには、その表示をクリックします。

## フォルダー
menu: ファイル > フォルダーを追加

SQLファイルのあるフォルダーを追加すると、**ファイル一覧**パネルに表示されます。このパネルでは、ファイルの作成、名前の変更、削除ができます。

フォルダー内のSQLファイルを常に同じデータソースで実行するには、フォルダーを右クリックして**データソース**を選択します。ファイルごとに指定することもできます。

## データファイルのクエリ
menu: ファイル > データファイルをクエリ

Parquet、CSV、JSONのファイルを、データベースにインポートせずにSQLでクエリできます。ファイルを選択するか、**ファイル一覧**パネルでファイルを右クリックして**SQLでクエリ**を選択します。Parquetファイルは、ウィンドウにドラッグして開くこともできます。

![Parquetファイルに対するクエリ](data-files)

ファイルは[DuckDB](databases#duckdb)で読み込まれます。クエリでは、テーブルの代わりにファイルのパスを入力します。`'/data/sales-*.parquet'`のように、`*`で名前の任意の部分を表すことができます。

## CSVファイルをテーブルとして編集

CSVファイルをテーブルとして編集できます。ファイルを開き、**テーブルとして編集**をクリックします。セルの編集や行の追加と削除を行ったら、{file.save}キーを押してファイルを保存します。

: すべての行のフィールド数が同じである必要があります。ファイルサイズの上限は100 MBです。

## 以前のバージョン
menu: 編集 > 以前のバージョン

コンソールとファイルを、以前のバージョンに戻すことができます。バージョンは1分につき最大1つ保存され、30日間保持されます。以前のバージョンを現在のテキストと比較し、特定の行だけ、またはテキスト全体を復元できます。

削除したファイルを復元するには、同じ名前の空のファイルを作成し、以前のバージョンを開きます。

## コマンドライン

ターミナルから、ファイルを開く、比較する、マージする、SQLを検査する、整形する、データソースを管理するなどの操作ができます。

```
ripgrip report.sql --line 20
ripgrip diff old.sql new.sql
ripgrip merge ours.sql theirs.sql base.sql merged.sql
ripgrip inspect queries/
ripgrip format report.sql
ripgrip sources
```

すべてのコマンドとオプションを表示するには、`ripgrip --help`と入力します。

macOSでは、最初にプログラムへのリンクを作成します。

```
sudo ln -s /Applications/ripgrip.app/Contents/MacOS/ripgrip /usr/local/bin/ripgrip
```

ripgripをGitのエディターとして使用するには、次のコマンドを入力します。

```
git config --global core.editor "ripgrip --wait"
```

Gitのマージの競合をripgripで解決するには、次のコマンドを入力します。その後、`git mergetool -t ripgrip`を使用します。

```
git config --global mergetool.ripgrip.cmd 'ripgrip merge "$LOCAL" "$REMOTE" "$BASE" "$MERGED"'
git config --global mergetool.ripgrip.trustExitCode true
```
