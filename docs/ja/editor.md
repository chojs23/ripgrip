# SQLエディター

## 入力候補
key: editor.complete

入力を始めると、候補が表示されます。矢印キー、または{=ctrl-n}キーと{=ctrl-p}キーで項目を選択し、{=enter}キーまたは{=tab}キーを押して挿入します。

![JOINの後に表示された結合の候補](completion)

テーブル名、列名、キーワードのほかに、次の項目も候補として表示されます。

- 外部キーに基づく結合句の全体
- 別名とドットの後: すべての列
- `INSERT INTO customers`の後: 1行分のすべての値
- `SELECT`または`GROUP BY`の後: すべての列をまとめて
- `USE`の後: データベース名
- `::`の後と新しい列: データ型

入力候補の設定は、**設定** > **SQLエディター**で変更できます。たとえば、テーブル名にエイリアスを付けたり、現在のスキーマの名前だけを表示したりできます。

`EXECUTE` や `PREPARE … FROM` の後の文字列など、文字列内のSQLも色分けと補完の対象になります。その他の文字列では、前に `/* language=SQL */` と入力します。

## テンプレート
menu: コード > SQLテンプレート

テンプレートを使用すると、短い名前を入力して、よく使うSQLを挿入できます。たとえば、`sel`と入力して一覧から選択すると、`SELECT * FROM`が挿入されます。テンプレートにプレースホルダーが含まれている場合は、{=tab}キーを押すと次のプレースホルダーに移動します。

![テンプレートの一覧](templates)

独自のテンプレートを作成することもできます。

1. テンプレートとして使用するSQLを選択します。
2. **コード**メニューの**テンプレートとして保存…**を選択します。
3. プレースホルダーを`${name}`の形式で入力します。`${selected}`は、テンプレートの使用時に選択しているテキストに置き換えられます。

テーブル名や列名の後に、ドットに続けて入力するテンプレートもあります。たとえば、`orders.from`は`SELECT * FROM orders`に、`total.between`は列`total`に対する条件に置き換えられます。

| 入力する位置 | テンプレート |
| --- | --- |
| テーブル名の後 | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| 列名の後 | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## SQLのチェックと修正
key: editor.changes editor.next-problem

存在しない名前、`= NULL`、`WHERE`のない`DELETE`など、SQLに問題がある箇所には下線が表示されます。

- 修正候補を表示するには、{editor.changes}キーを押します。
- 次の問題に移動するには、{editor.next-problem}キーを押します。

![間違った名前と修正候補](editor-fixes)

{editor.changes}キーは、問題のないSQLを書き換えるときにも使用できます。たとえば、次のような変更ができます。

- `*`をすべての列名に置き換える
- サブクエリを`WITH`に移動する
- 複数の`OR`条件を`IN`にまとめる

チェック項目は、**設定** > **SQLチェック**で個別にオフにできます。開いているタブの問題は、**問題**パネルに一覧表示されます。

## 情報の表示と移動
key: editor.describe editor.definition

名前にマウスポインターを合わせると、テーブルの列、列の型、関数の引数が表示されます。カーソル位置の名前には、次のショートカットを使用できます。

- {editor.describe}: 情報を表示
- {editor.arguments}: 関数の引数の表示
- {editor.definition}: 定義に移動
- {editor.data}: テーブルのデータを表示
- {editor.next-usage}: 同じ名前が使用されている次の箇所に移動
- {editor.usages}: すべてのコンソールとファイルから名前を検索
- {editor.rename}: 名前を変更

名前を変更すると、SQL文の中で使用されている別名、列名、テーブル名がすべて変更されます。データベース内の名前は変更されません。

## SQLの整形
menu: コード > SQLを整形
key: editor.format

SQLの改行とインデントを統一できます。SQL文を選択している場合は、選択した部分だけが整形されます。選択していない場合は、テキスト全体が整形されます。

```sql
select id,total from orders where status='paid' and total>100
```

上のSQLは、次のように整形されます。

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![設定の「SQL整形」ページ](settings-format)

整形の方法は、**設定** > **SQL整形**で変更できます。

## 編集のショートカット

| | |
| --- | --- |
| {editor.duplicate} | 行または選択範囲を複製 |
| {editor.delete-line} | 行を削除 |
| {editor.move-line-up} {editor.move-line-down} | 行を上または下に移動 |
| {editor.comment} | 行をコメント化、またはコメントを解除 |
| {editor.next-occurrence} | 次にある同じ単語を選択範囲に追加 |
| {editor.columns} | 矩形選択 |
| {editor.extend} {editor.shrink} | 選択範囲を拡大または縮小 |
| {editor.surround} | 選択範囲を`coalesce( )`や`CASE`などで囲む |
| {paste-earlier} | 以前にコピーしたテキストを貼り付け |

## マクロ
menu: 編集 > マクロ

エディターでのキー操作を記録し、繰り返し実行できます。

1. **マクロ** > **マクロの記録を開始または停止**を選択します。
2. キーボードでテキストを編集します。
3. ステータスバーの**マクロを記録中**をクリックし、マクロを保存する場合は名前を入力します。

直前に記録したマクロを繰り返すには、**最後のマクロを実行**を選択します。保存したマクロは**マクロを実行…**から選択します。

## Vimモード

エディターでVimのキーを使用するには、**設定** > **SQLエディター**で**Vim モード**をオンにします。現在のモードは、ステータスバーに表示されます。

| | |
| --- | --- |
| `is` `as` | カーソル位置のSQL文（例: `dis`、`yas`） |
| `gc` | コメント化、またはコメントを解除（1行の場合は`gcc`） |
| `gd` | 定義に移動 |
| `/` `?` | 下方向または上方向に検索 |
| `:s` `:%s` | 現在の行またはテキスト全体で置換 |
| `:w` `:q` `:wq` | タブの保存、閉じる、保存して閉じる |

WindowsとLinuxのノーマルモードとビジュアルモードでは、`Ctrl+B`、`Ctrl+D`、`Ctrl+F`、`Ctrl+R`、`Ctrl+U`、`Ctrl+V`はVimのキーとして動作します。

## 長いスクリプト

多くのSQL文を含むスクリプトでは、{editor.statements}キーを押すと、SQL文の一覧が表示されます。次のSQL文に移動するには、{editor.next-statement}キーを押します。

SQL文を折りたたむには、行の横にある矢印をクリックします。`-- region`と`-- endregion`で囲んだ行は、まとめて折りたたむことができます。
