# 対応データベース
どのデータベースで何が使えるか。

閲覧、クエリ、編集、グラフ、エクスポートは、すべてのデータベースで使えます。[MongoDB](mongodb)、[Redis](redis)、[DynamoDB](dynamodb)にはそれぞれのページがあります。その他のデータベースは次のとおりです。

| | PostgreSQL | CockroachDB | Redshift | MySQL、MariaDB | SQLite | SQL Server |
| --- | --- | --- | --- | --- | --- | --- |
| [実行済みの変更を元に戻す](safe-changes#undo) | ○ | ○ | | ○ | ○ | ○ |
| [実行計画の計測](plans#measure) | ○ | ○ | | ○ | | ○ |
| [デバッガー](debugger) | ○ | | | | | |
| [ダイアログでのテーブル変更](schemas) | ○ | ○ | 一部 | ○ | ○ | ○ |
| [ER図](diagrams) | ○ | ○ | ○ | ○ | ○ | ○ |
| [構造の比較](compare#structure) | ○ | ○ | | ○ | ○ | ○ |
| [ダンプ](import-export#dumps) | ○ | ○ | | ○ | ○ | ○ |
| [テストデータ](test-data) | ○ | ○ | | ○ | ○ | ○ |
| [データを検索](search#in-data) | ○ | ○ | ○ | ○ | ○ | ○ |
| [データベースの診断](check) | ○ | ○ | | ○ | ○ | ○ |
| [ユーザーと権限](permissions) | ○ | ○ | | ○ | | ○ |
| [ロック](status#locks) | ○ | ○ | ○ | ○ | | ○ |
| [複数のデータソース](data-sources#joined) | ○ | ○ | ○ | ○ | ○ | ○ |

## バージョン

PostgreSQL 17、CockroachDB 25.4、MySQL 8.4、MariaDB 10.6と11.8、SQL Server 2022、MongoDB 8、Redis 5～8、DynamoDB Localでテストしています。

## Redshift

Redshiftへの対応は、公式ドキュメントをもとに作ったものです。実際のクラスターではまだ試していません。

## ログイン方法

すべてのデータベースで、ユーザーとパスワード、サーバーが対応していれば証明書、SSHを使えます。Windows認証、Kerberos、Microsoft Entra、RDSとRedshiftのIAM認証には対応していません。
