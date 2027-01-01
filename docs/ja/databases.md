# 対応データベース

データの表示と編集、クエリの実行、グラフの作成、データのエクスポートは、対応しているすべてのデータベースで行えます。その他の機能は、次の表に示すように、データベースによって異なります。[MongoDB](mongodb)、[Redis](redis)、[DynamoDB](dynamodb)については、それぞれのページを参照してください。

| | PostgreSQL | CockroachDB | Redshift | MySQL、MariaDB | SQLite | DuckDB | ClickHouse | SQL Server | Oracle |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| [実行済みの変更の取り消し](safe-changes#undo) | ○ | ○ | | ○ | ○ | ○ | | ○ | ○ |
| [クエリの計測](plans#measure) | ○ | ○ | | ○ | | ○ | | ○ | |
| [デバッガー](debugger) | ○ | | | | | | | | |
| [ダイアログでのテーブルの変更](schemas) | ○ | ○ | 一部 | ○ | ○ | ○ | 一部 | ○ | ○ |
| [ER図](diagrams) | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ |
| [構造の比較](compare#structure) | ○ | ○ | | ○ | ○ | ○ | | ○ | ○ |
| [SQLファイルのデータソース](data-sources#sql-files) | ○ | ○ | 一部 | ○ | ○ | ○ | ○ | ○ | ○ |
| [ダンプ](import-export#dumps) | ○ | ○ | | ○ | ○ | ○ | | ○ | ○ |
| [テストデータ](test-data) | ○ | ○ | | ○ | ○ | ○ | ○ | ○ | ○ |
| [テーブル内の値の検索](search#in-data) | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ |
| [データベースの診断](check) | ○ | ○ | | ○ | ○ | | | ○ | ○ |
| [ユーザーと権限](permissions) | ○ | ○ | | ○ | | | | ○ | |
| [ロック](status#locks) | ○ | ○ | ○ | ○ | | | | ○ | ○ |
| [複数のデータソースに対するクエリ](data-sources#joined) | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ |

## 動作確認済みのバージョン

PostgreSQL 17、CockroachDB 25.4、ClickHouse 24.8～26.12、MySQL 8.4、MariaDB 10.6と11.8、SQL Server 2022、Oracle 21cと26ai、MongoDB 8、Redis 5～8、DynamoDB Localで動作を確認しています。

Redshiftには、Redshiftのドキュメントに基づいて対応しています。実際のクラスターでの動作は、まだ確認していません。

## DuckDB

DuckDB 2.0はripgripに含まれています。ファイルを選択するか、**ファイル**を空にしてメモリ内で作業します。メモリ内のテーブルは、ripgripを終了すると削除されます。

: DuckDBのファイルをripgripで開いている間は、ほかのプログラムで開くことができません。読み取りだけを行うプログラムと共有するには、データソースの「オプション」ページで**読み取り専用**を選択します。

## ClickHouse

ClickHouseにはHTTPで接続します。ポートは8123、TLSを使用する場合は8443です。

テーブルのタブで行を編集できます。ClickHouseにはトランザクションがないため、変更は1件ずつ保存されます。ソートキーの列と、同じ内容が複数ある行は変更できません。

: 26.3より前のClickHouseでは、オプションで別の**タイムゾーン**を選択しても、保存された時刻はサーバーのタイムゾーンで表示されます。

## Oracle

Oracle 12以降に接続できます。Oracleクライアントは必要ありません。内蔵しているOracle製ドライバーは、まだベータ版です。

**サービス**にサービス名またはSIDを入力します。管理者としてログインするには、`sys as sysdba`のようにユーザーを入力します。

Oracleは構造を変更するたびにトランザクションをコミットするため、構造の変更はロールバックできません。

[サーバーの状態](status)を表示するには、`SELECT ANY DICTIONARY`権限または`SELECT_CATALOG_ROLE`ロールが必要です。

: バージョン23より前のサーバーでは、データソースが**読み取り専用**でも、データを変更する関数をクエリから呼び出せます。

## 認証方式

ユーザー名とパスワードでログインできます。サーバーが対応している場合は、証明書も使用できます。SSH経由の接続は、すべてのデータベースで使用できます。

SQL Serverでは、データソースの「オプション」ページにある**ログイン方法**で、次の方式も選択できます。

- **Azure CLI**: `az`にログインしているMicrosoft Entraアカウント
- **ブラウザー (Entra ID)**: ブラウザーで選択したMicrosoft Entraアカウント。リダイレクトURIが`http://localhost`のアプリのクライアントIDが必要です
- **サービスプリンシパル**: Microsoft EntraのアプリのクライアントIDとクライアントシークレット
- **Windowsアカウント**: 現在のユーザーのアカウント（Windows）
- **Kerberos**: `kinit`で取得したチケット（macOS、Linux）

Microsoft EntraとWindowsアカウントでのログインは、Azure SQLおよび実際のWindowsドメインではまだテストしていません。

RDSとRedshiftのIAM認証には対応していません。
