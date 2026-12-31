# 用語集

DDL #ddl
: データ定義言語 (Data Definition Language) の略です。テーブルやビューなどのオブジェクトを作成するSQLを指します。

MCP #mcp
: Model Context Protocolの略です。AIツールがほかのプログラムに接続するために使用するプロトコルです。[MCPサーバー](mcp)を参照してください。

SQL文 #statement
: セミコロンで終わる、1つのSQLコマンドです。

SQL方言 #dialect
: データベースごとに異なるSQLの仕様です。データソースの種類に基づいて自動的に選択されます。

仮想外部キー #virtual-foreign-key
: [ripgripにのみ](tables#follow)保存される、テーブル間の関連付けです。

コンソール #console
: データソースで実行するSQLを作成するためのエディターです。[クエリコンソール](console)を参照してください。

実行計画 #plan
: データベースがクエリを処理する順序と方法です。[実行計画](plans)を参照してください。

スキーマ #schema
: データベース内のテーブルをまとめる、名前の付いたグループです。MySQLでは、スキーマとデータベースは同じものを指します。

セッション #session
: データベースサーバーへの接続です。セッションごとに、独自の設定、一時テーブル、トランザクションがあります。

追加したフォルダー #attached-folder
: [ファイル一覧](files#folders)パネルに表示される、コンピューター上のフォルダーです。

データソース #data-source
: データベースへの接続に必要な情報です。[データソース](data-sources)を参照してください。

テンプレート #template
: [短い名前](editor#templates)を入力して挿入できるSQLです。

トランザクション #transaction
: まとめてコミットまたはロールバックされる、一連のSQL文です。

パラメーター #parameter
: `:name`など、クエリ内で値の代わりに使用するプレースホルダーです。値は[クエリの実行時](console#parameters)に入力します。

反映 #submit
: テーブルで行った変更をデータベースに保存することです。

複数のデータソース #joined-data-source
: [複数のデータソース](data-sources#joined)にあるテーブルのデータを、1つのクエリで取得できるデータソースです。

未反映の変更 #pending-changes
: テーブルで行った変更のうち、まだ[反映](editing#submit)していないものです。

ロック #lock
: 複数のセッションが同じテーブルや行を同時に変更することを防ぐ仕組みです。[ロック](status#locks)を参照してください。
