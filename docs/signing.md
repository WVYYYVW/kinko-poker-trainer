# アプリの署名

## macOS

GitHub の Secrets に下の 5 つを登録しておくと、`build` が Developer ID で署名し、Apple の公証まで受けた dmg を作ります。1 つも登録していなければ仮の署名で作り、一部だけなら止まって足りない名前を出します。

| Secret | 中身 |
|---|---|
| `APPLE_CERTIFICATE` | 証明書と秘密鍵をまとめた `kinko.p12` を base64 にしたもの |
| `APPLE_CERTIFICATE_PASSWORD` | `kinko.p12` を作る時に決めたパスワード |
| `APPLE_ID` | Apple Developer Program に登録した Apple アカウントのメールアドレス |
| `APPLE_PASSWORD` | そのアカウントで発行した「アプリ用パスワード」(ふだんのパスワードではない) |
| `APPLE_TEAM_ID` | [メンバーシップの詳細](https://developer.apple.com/account#MembershipDetailsCard)にある 10 文字のチーム ID |

### 準備 (Windows の PowerShell だけでできます)

[Apple Developer Program](https://developer.apple.com/jp/programs/enroll/) への登録 (年 99 米ドル) が必要です。作業はリポジトリの外のフォルダで行い、`kinko.key` と `kinko.p12` は人に渡さず、なくさないように保管します。

1. 秘密鍵と申請書を作る。

   ```powershell
   $openssl = 'C:\Program Files\Git\usr\bin\openssl.exe'
   & $openssl req -new -newkey rsa:2048 -noenc -keyout kinko.key -out kinko.csr -subj '/CN=KINKO'
   ```

2. [証明書の作成ページ](https://developer.apple.com/account/resources/certificates/add)で **Developer ID Application** を選び、`kinko.csr` を渡して、できた `developerID_application.cer` を同じフォルダに保存する。

3. 証明書と秘密鍵を 1 つにまとめる。途中で聞かれるパスワードが `APPLE_CERTIFICATE_PASSWORD` になる。

   ```powershell
   & $openssl x509 -inform der -in developerID_application.cer -out kinko.pem
   & $openssl pkcs12 -export -inkey kinko.key -in kinko.pem -out kinko.p12
   ```

4. [Apple アカウント](https://account.apple.com/)の「サインインとセキュリティ」で、アプリ用パスワードを発行する。

5. 5 つを登録する。最初の行が証明書で、残りは値を聞かれるので貼り付ける。

   ```powershell
   gh secret set APPLE_CERTIFICATE -R WVYYYVW/kinko-poker-trainer --body ([Convert]::ToBase64String([IO.File]::ReadAllBytes("$PWD\kinko.p12")))
   'APPLE_CERTIFICATE_PASSWORD', 'APPLE_ID', 'APPLE_PASSWORD', 'APPLE_TEAM_ID' | ForEach-Object { gh secret set $_ -R WVYYYVW/kinko-poker-trainer }
   ```

証明書の名義は登録した人や会社の名前になり、アプリの署名を調べた人にも見えます。

## Windows

[SignPath Foundation](https://signpath.org/) の、オープンソース向けの無料の署名を使います。証明書の名義は SignPath Foundation です。`build` は、アプリに署名してからインストーラーに詰め、インストーラーにも署名します。アンインストーラーには署名が付きません。

GitHub の Variables に `SIGNPATH_ORGANIZATION_ID` がなければ、未署名で作ります。

### 準備

1. リポジトリを公開し、[申請フォーム](https://signpath.org/apply)を送る。広く使われているか信頼されていることを示すリンクが必須で、断られることもある。
2. 承認されたら、SignPath で GitHub.com の Trusted Build System をプロジェクトにつなぐ。プロジェクトの slug は `kinko-poker-trainer` にする。
3. Artifact configuration を 2 つ作る。slug は `app` と `installer` で、中身は [signpath/app.xml](signpath/app.xml) と [signpath/installer.xml](signpath/installer.xml)。
4. Signing policy の slug は、本番を `release-signing`、試験用を `test-signing` にする。
5. GitHub に登録する。

   ```powershell
   gh variable set SIGNPATH_ORGANIZATION_ID -R WVYYYVW/kinko-poker-trainer
   gh secret set SIGNPATH_API_TOKEN -R WVYYYVW/kinko-poker-trainer
   ```

6. `build` を手動で実行し、試験用の署名が付くことを確かめる。

### 版を公開する時

`v` で始まるタグを push すると、SignPath に承認の依頼が 2 回届きます (アプリとインストーラー)。どちらも 2 時間以内に承認します。リリースの説明には、README の「Code signing policy」へのリンクを入れます。

## アプリの更新に使う署名

アプリの「アプリの更新」は、上の 2 つとは別の、このアプリ専用の鍵で署名したファイルだけを入れます。鍵は最初に 1 度だけ作ります。

```powershell
powershell -ExecutionPolicy Bypass -File scripts\update-key.ps1
```

- 秘密の鍵を `~\.kinko\update.key` に作り、GitHub の Secrets に `TAURI_SIGNING_PRIVATE_KEY` として登録します。公開鍵は `src-tauri/tauri.conf.json` に書きます。
- 秘密の鍵は人に渡さず、別の場所にも控えを取ります。なくしたり作り直したりすると、それまでの版からはアプリの中で更新できなくなり、入れ直してもらうことになります。

### 版を公開する時

1. `src-tauri/tauri.conf.json`、`src-tauri/Cargo.toml`、`engine/Cargo.toml` の版の番号を上げ、`CHANGELOG.md` に同じ番号の見出しを足す。
2. `v` で始まるタグを push する。`build` が、更新用のファイルと `latest.json` も作る。
3. リリースに、dmg、`setup.exe`、`.app.tar.gz`、`latest.json` を全部付ける。`latest.json` がないと、アプリは新しい版を見つけられない。
