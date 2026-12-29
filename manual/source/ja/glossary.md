# 用語集
このマニュアルとripgripで使う言葉です。

DDL #ddl
: テーブルやビューなどのオブジェクトを作成するSQL。data definition language (データ定義言語) の略です。

MCP #mcp
: Model Context Protocol。AIツールがほかのプログラムを使うための仕組みです。[MCPサーバー](mcp)を参照してください。

SQL文 #statement
: セミコロンまでの、完結した1つのSQL。

SQL方言 #dialect
: データベースごとに少しずつ異なるSQL。ripgripはデータソースに合わせて選びます。

仮想外部キー #virtual-foreign-key
: [ripgripの中だけ](tables#follow)にある、2つのテーブルのつながり。

コンソール #console
: データソースに属し、自動で保存されるSQLのテキスト。[クエリコンソール](console)を参照してください。

実行計画 #plan
: サーバーがクエリに答えるまでの手順。[実行計画](plans)を参照してください。

スキーマ #schema
: データベースの中でテーブルをまとめる、名前の付いたグループ。MySQLでは、スキーマとデータベースは同じものです。

セッション #session
: サーバーとの1つの接続。設定、一時テーブル、トランザクションを個別に持ちます。

追加したフォルダー #attached-folder
: [ファイル一覧](files#folders)パネルに表示する、コンピューター上のフォルダー。

データソース #data-source
: 保存したデータベース接続。[データソース](data-sources)を参照してください。

テンプレート #template
: [短い名前](editor#templates)で挿入する、入力位置の付いたSQL。

トランザクション #transaction
: まとめて適用されるか、まったく適用されないかのどちらかになる、複数のSQL文。

パラメーター #parameter
: `:name`のような、クエリの中の空欄。値は[実行時](console#parameters)に尋ねます。

反映 #submit
: 未反映の変更をすべてデータベースに書き込むこと。

複数のデータソース #joined-data-source
: ほかの複数のデータソースから[1つのクエリで](data-sources#joined)読み取るデータソース。

未反映の変更 #pending-changes
: テーブルで編集し、まだ[反映](editing#submit)していない内容。

ロック #lock
: ほかのセッションが同時に変更しないように、セッションがテーブルや行を押さえている状態。[ロック](status#locks)を参照してください。
