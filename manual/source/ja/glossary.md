# 用語集

DDL #ddl
: データ定義言語 (Data Definition Language) の略です。テーブルやビューなどのオブジェクトを作成するSQLを指します。

MCP #mcp
: Model Context Protocolの略です。AIツールがほかのプログラムにアクセスするためのプロトコルです。[MCPサーバー](mcp)を参照してください。

SQL文 #statement
: セミコロンで終わる、1つの完結したSQLコマンドです。

SQL方言 #dialect
: データベースごとに異なるSQLの仕様です。ripgripが、データソースの種類に応じて選択します。

仮想外部キー #virtual-foreign-key
: [ripgripの中だけ](tables#follow)にある、2つのテーブルの関連付けです。

コンソール #console
: データソースに属するSQLのテキストです。内容はripgripが保存します。[クエリコンソール](console)を参照してください。

実行計画 #plan
: サーバーがクエリを実行する手順です。[実行計画](plans)を参照してください。

スキーマ #schema
: データベース内のテーブルをまとめる、名前の付いたグループです。MySQLでは、スキーマとデータベースは同じものを指します。

セッション #session
: サーバーへの接続です。セッションごとに、独自の設定、一時テーブル、トランザクションがあります。

追加したフォルダー #attached-folder
: [ファイル一覧](files#folders)パネルに追加した、コンピューター上のフォルダーです。

データソース #data-source
: データベースへの接続設定を保存したものです。[データソース](data-sources)を参照してください。

テンプレート #template
: [名前](editor#templates)を入力して挿入する、プレースホルダー付きの定型のSQLです。

トランザクション #transaction
: まとめてコミットまたはロールバックする、一連のSQL文です。

パラメーター #parameter
: `:name`など、クエリ内のプレースホルダーです。値は[クエリの実行時](console#parameters)に入力します。

反映 #submit
: 未反映の変更をデータベースに保存する操作です。

複数のデータソース #joined-data-source
: [ほかの複数のデータソース](data-sources#joined)から、1つのクエリでデータを読み取るデータソースです。

未反映の変更 #pending-changes
: テーブルに加えた変更のうち、まだ[反映](editing#submit)していないものです。

ロック #lock
: ほかのセッションがテーブルや行を同時に変更できないようにする仕組みです。[ロック](status#locks)を参照してください。
