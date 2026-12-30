# 対応データベース

データの閲覧と編集、クエリ、グラフ、エクスポートは、対応しているすべてのデータベースで使用できます。その他の機能の対応状況は、次の表のとおりです。[MongoDB](mongodb)、[Redis](redis)、[DynamoDB](dynamodb)については、それぞれのページを参照してください。

| | PostgreSQL | CockroachDB | Redshift | MySQL、MariaDB | SQLite | SQL Server |
| --- | --- | --- | --- | --- | --- | --- |
| [実行済みの変更の取り消し](safe-changes#undo) | ○ | ○ | | ○ | ○ | ○ |
| [クエリの計測](plans#measure) | ○ | ○ | | ○ | | ○ |
| [デバッガー](debugger) | ○ | | | | | |
| [ダイアログでのテーブルの変更](schemas) | ○ | ○ | 一部 | ○ | ○ | ○ |
| [ER図](diagrams) | ○ | ○ | ○ | ○ | ○ | ○ |
| [構造の比較](compare#structure) | ○ | ○ | | ○ | ○ | ○ |
| [ダンプ](import-export#dumps) | ○ | ○ | | ○ | ○ | ○ |
| [テストデータ](test-data) | ○ | ○ | | ○ | ○ | ○ |
| [テーブル内の値の検索](search#in-data) | ○ | ○ | ○ | ○ | ○ | ○ |
| [データベースの診断](check) | ○ | ○ | | ○ | ○ | ○ |
| [ユーザーと権限](permissions) | ○ | ○ | | ○ | | ○ |
| [ロック](status#locks) | ○ | ○ | ○ | ○ | | ○ |
| [複数のデータソースに対するクエリ](data-sources#joined) | ○ | ○ | ○ | ○ | ○ | ○ |

## 動作確認済みのバージョン

PostgreSQL 17、CockroachDB 25.4、MySQL 8.4、MariaDB 10.6と11.8、SQL Server 2022、MongoDB 8、Redis 5～8、DynamoDB Localで動作を確認しています。

Redshiftには、Redshiftのドキュメントに基づいて対応しています。実際のクラスターでの動作確認は、まだ行っていません。

## 認証方式

ユーザー名とパスワードでログインします。サーバーが対応している場合は、証明書も使用できます。SSH接続は、すべてのデータベースで使用できます。Windows認証、Kerberos認証、Microsoft Entra、およびRDSとRedshiftのIAM認証には対応していません。
