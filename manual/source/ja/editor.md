# SQLエディター
SQLを書くための入力候補、チェック、ショートカットです。どれもデータベースのテーブルと、サーバーのSQL方言に合わせて動きます。

## 入力候補
key: editor.complete

入力中に候補が出ます。{=enter}か{=tab}で確定し、矢印キーか{=ctrl-n}と{=ctrl-p}で移動します。

![JOINの後に出る結合の候補](completion)

名前とキーワードのほかに、次のものが出ます。

- 外部キーから作った結合条件付きのJOIN
- 別名とドットの後に、すべての列
- `INSERT INTO customers`の後に、1行分の値
- `USE`の後に、データベース

## テンプレート
menu: コード > SQLテンプレート

`sel`と入力して候補を選ぶと、`SELECT * FROM`が入ります。{=tab}で次の入力位置に移動します。

![テンプレートの一覧](templates)

自分で作るには、SQLを選択して**コード**メニューの**テンプレートとして保存…**を選びます。入力位置は`${name}`と書き、選択したSQLが入る場所は`${selected}`と書きます。

名前の後ろに付けて使うテンプレートもあります。`orders.from`は`SELECT * FROM orders`に、`total.between`は条件になります。

| 付ける場所 | テンプレート |
| --- | --- |
| テーブル | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| 列 | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## チェックと修正
key: editor.changes editor.next-problem

問題のある箇所には波線が付きます。存在しない名前、`= NULL`、`WHERE`のない`DELETE`など、チェックは全部で38種類あります。{editor.changes}で修正の候補が出ます。{editor.next-problem}で次の問題に移動します。

![間違った名前と修正の候補](editor-fixes)

{editor.changes}は、問題がない場所でも使えます。`*`をすべての列に置き換える、サブクエリを`WITH`に移す、並んだ`OR`を`IN`にまとめる、といった書き換えができます。

チェックは**設定** > **SQLチェック**で1つずつオフにできます。開いているタブの問題は、**問題**パネルに一覧で出ます。

## 調べる、移動する
key: editor.describe editor.definition

名前にマウスを重ねるか{editor.describe}を押すと、テーブルの列、列の型、関数の引数などが表示されます。{editor.definition}で定義へ移動します。{editor.data}でテーブルのデータを開きます。

{editor.next-usage}で、同じ名前の次の使用箇所に移動します。{editor.rename}では、別名、列、テーブルの名前をSQL文の中でまとめて変更します。データベースの側は変わりません。

## 整形
menu: コード > SQLを整形
key: editor.format

```sql
select id,total from orders where status='paid' and total>100
```

これが次のようになります。

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![設定の「SQL整形」ページ](settings-format)

設定項目は19個あります。変更すると、その場で例に反映されます。

## すばやく編集する

| | |
| --- | --- |
| {editor.duplicate} | 行または選択範囲を複製 |
| {editor.delete-line} | 行を削除 |
| {editor.move-line-up} {editor.move-line-down} | 行を移動 |
| {editor.comment} | 行をコメントにする、または元に戻す |
| {editor.next-occurrence} | 次の同じ語も選択し、複数のカーソルで編集 |
| {editor.columns} | 矩形選択 |
| {editor.extend} {editor.shrink} | 選択範囲を語、条件、句、SQL文の単位で広げる、狭める |
| {editor.surround} | 選択範囲を`coalesce( )`や`CASE`などで囲む |
| {paste-earlier} | 以前コピーしたものを貼り付け |

## 長いスクリプト

{editor.statements}で、スクリプトのSQL文を一覧にします。{editor.next-statement}で次のSQL文に移動します。行の横の矢印をクリックすると折りたたみます。`-- region`から`-- endregion`までの行は、まとめて折りたためます。
