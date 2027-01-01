# クイックスタート

## インストール

| OS | ダウンロード | |
| --- | --- | --- |
| macOS | [Appleシリコン](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-macos-arm64.dmg)、[Intel](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-macos-x86_64.dmg) | ファイルを開き、ripgripを「アプリケーション」フォルダーにドラッグします |
| Windows | [.exe](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-windows-x64-setup.exe), [.zip](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-windows-x64.zip) | インストーラーを実行するか、.zip ファイルを展開して `ripgrip.exe` を実行します |
| Linux | [.deb](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-linux-x86_64.deb)、[.AppImage](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-linux-x86_64.AppImage) | パッケージをインストールします。AppImageの場合は、実行権限を付けて起動します |

macOSでは、[Homebrew](https://brew.sh)でもインストールできます。

```
brew install --cask chojs23/tap/ripgrip
```

ripgripはAppleの公証を受けていません。Homebrewでインストールすると、アプリの隔離属性が削除されるため、次のセキュリティの警告は表示されません。

ripgripを初めて開くと、macOSとWindowsではセキュリティの警告が表示されます。次の手順で開きます。

- macOS：「システム設定」>「プライバシーとセキュリティ」で「このまま開く」をクリックします。
- Windows：「詳細情報」をクリックし、「実行」をクリックします。

ソースコードからビルドする場合は、[rustup](https://rustup.rs)をインストールし、ソースコードのフォルダーで次のコマンドを実行します。

```
cargo run --release
```

## データベースへの接続
menu: ファイル > データソース
key: sources

データベースに接続するには、接続情報をデータソースとして追加します。

1. **新しいデータソース**をクリックします。
2. データベースの種類を選択します。
3. ホスト、ユーザー、パスワードを入力します。接続URLがある場合は、代わりに**URL**に貼り付けることもできます。
4. **接続テスト**をクリックします。
5. **OK**をクリックします。

SQLiteとDuckDBのファイルは、データソースを追加しなくても開くことができます。ファイルをウィンドウにドラッグするか、ripgripで開きます。

: SSHやTLSなど、その他の接続オプションについては、[データソース](data-sources)を参照してください。

## テーブルの表示

エクスプローラーでデータソースを展開し、テーブルをダブルクリックすると、データが表示されます。

- データを並べ替えるには、列名をクリックします。
- 値を編集するには、セルをダブルクリックします。変更は、[反映](editing#submit)するとデータベースに保存されます。

## クエリの実行
menu: 実行 > 実行または反映
key: run

1. {console.new}キーを押して、コンソールを開きます。
2. クエリを入力します。
3. {run}キーを押します。

カーソル位置のクエリが実行され、コンソールの下に結果が表示されます。

![コンソールのクエリとその結果](overview)

## テーブルやコマンドの検索
key: go-to commands

テーブル、列、コンソール、ファイルを検索するには、{go-to}キーを押し、名前の一部を入力します。コマンドや設定を検索するには、{commands}キーを押します。
