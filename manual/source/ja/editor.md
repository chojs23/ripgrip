# SQLエディター

## 入力候補
key: editor.complete

入力中に候補の一覧が表示されます。矢印キー、または{=ctrl-n}キーと{=ctrl-p}キーで候補を選択し、{=enter}キーまたは{=tab}キーで挿入します。

![JOINの後に表示された結合の候補](completion)

名前とキーワードのほかに、次の候補が表示されます。

- 外部キーに基づく結合句の全体
- 別名とドットの後では、すべての列
- `INSERT INTO customers`の後では、1行分の値
- `USE`の後では、データベース名

## テンプレート
menu: コード > SQLテンプレート

テンプレートは、名前を入力して挿入する定型のSQLです。たとえば、`sel`と入力すると`SELECT * FROM`が挿入されます。{=tab}キーを押すと、次のプレースホルダーに移動します。

![テンプレートの一覧](templates)

テンプレートを作成するには、SQLを選択し、**コード**メニューの**テンプレートとして保存…**を選択します。プレースホルダーは`${name}`の形式で記述します。`${selected}`は、選択したテキストに置き換えられます。

名前の後に続けて入力するテンプレートもあります。`orders.from`は`SELECT * FROM orders`に、`total.between`は`total`の条件に置き換えられます。

| 入力する位置 | テンプレート |
| --- | --- |
| テーブル名の後 | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| 列名の後 | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## SQLのチェックと修正
key: editor.changes editor.next-problem

存在しない名前、`= NULL`、`WHERE`のない`DELETE`などの問題には、下線が表示されます。チェック項目は38個です。{editor.changes}キーを押すと修正候補が表示され、{editor.next-problem}キーを押すと次の問題に移動します。

![間違った名前と修正候補](editor-fixes)

{editor.changes}キーでは、`*`をすべての列に置き換える、サブクエリを`WITH`に移動する、複数の`OR`条件を`IN`にまとめる、といった書き換えもできます。

チェック項目は、**設定** > **SQLチェック**で個別にオフにできます。開いているタブの問題は、**問題**パネルに一覧表示されます。

## 情報の表示と移動
key: editor.describe editor.definition

名前にマウスポインターを合わせるか、{editor.describe}キーを押すと、テーブルの列、列の型、関数の引数が表示されます。定義に移動するには{editor.definition}キーを、テーブルのデータを開くには{editor.data}キーを押します。

{editor.next-usage}キーを押すと、同じ名前の次の使用箇所に移動します。{editor.rename}キーを押すと、SQL文に含まれる別名、列、テーブルの名前を変更できます。データベースは変更されません。

## SQLの整形
menu: コード > SQLを整形
key: editor.format

選択したSQL文を整形します。何も選択していない場合は、テキスト全体を整形します。

```sql
select id,total from orders where status='paid' and total>100
```

整形後のSQLは次のようになります。

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![設定の「SQL整形」ページ](settings-format)

整形の方法は、**設定** > **SQL整形**で変更できます。オプションは19個あり、変更の結果をページ内の例で確認できます。

## 編集のショートカット

| | |
| --- | --- |
| {editor.duplicate} | 行または選択範囲を複製 |
| {editor.delete-line} | 行を削除 |
| {editor.move-line-up} {editor.move-line-down} | 行を上または下に移動 |
| {editor.comment} | 行をコメント化、またはコメントを解除 |
| {editor.next-occurrence} | 次にある同じ単語を選択に追加 |
| {editor.columns} | 矩形選択 |
| {editor.extend} {editor.shrink} | 選択範囲を拡大または縮小 |
| {editor.surround} | 選択範囲を`coalesce( )`や`CASE`などで囲む |
| {paste-earlier} | クリップボードの履歴から貼り付け |

## 長いスクリプト

{editor.statements}キーを押すと、スクリプト内のSQL文が一覧表示されます。{editor.next-statement}キーを押すと、次のSQL文に移動します。SQL文を折りたたむには、行の横の矢印をクリックします。`-- region`と`-- endregion`の間の行は、まとめて折りたたむことができます。
