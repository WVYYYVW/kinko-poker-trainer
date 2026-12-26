# アプリの更新に使う署名の鍵を、最初に 1 度だけ作る。
#   1. 鍵を ~\.kinko\update.key に作る (もうあれば、それを使う)
#   2. 公開鍵を src-tauri\tauri.conf.json に書く
#   3. 秘密の鍵を GitHub の Secrets (TAURI_SIGNING_PRIVATE_KEY) に登録する
param([string]$Key = (Join-Path $HOME '.kinko\update.key'), [switch]$NoUpload)
$ErrorActionPreference = 'Stop'
$repo = 'WVYYYVW/kinko-poker-trainer'
$conf = Join-Path $PSScriptRoot '..\src-tauri\tauri.conf.json' | Resolve-Path

if (Test-Path $Key) {
  "前に作った鍵を使います: $Key"
} else {
  New-Item -ItemType Directory -Force (Split-Path $Key) | Out-Null
  npx --yes '@tauri-apps/cli@2' signer generate --ci -w $Key | Out-Null
  if ($LASTEXITCODE -or -not (Test-Path $Key)) { throw '鍵を作れませんでした' }
  "鍵を作りました: $Key"
}

$public = [IO.File]::ReadAllText("$Key.pub").Trim()
$text = [IO.File]::ReadAllText($conf)
$new = [regex]::Replace($text, '("pubkey":\s*")[^"]*(")', { param($m) $m.Groups[1].Value + $public + $m.Groups[2].Value })
if ($new -notmatch [regex]::Escape($public)) { throw 'tauri.conf.json に公開鍵を書けませんでした' }
[IO.File]::WriteAllText($conf, $new)
'公開鍵を tauri.conf.json に書きました'

if (-not $NoUpload) {
  gh secret set TAURI_SIGNING_PRIVATE_KEY -R $repo --body ([IO.File]::ReadAllText($Key).Trim())
  if ($LASTEXITCODE) { throw 'GitHub に登録できませんでした。gh auth login をしてから、もう一度実行してください' }
  'GitHub の Secrets に登録しました'
}
"終わりました。$Key は、なくすと今の版から更新できなくなります。人に渡さず、別の場所にも控えを取ってください。"
