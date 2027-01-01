# ビルドと構成

## ビルド

必要なもの: [Rust](https://www.rust-lang.org/ja/tools/install)、Node.js。Windows では C++ Build Tools と Windows SDK、macOS では Xcode Command Line Tools も必要です。

```sh
npx --yes @tauri-apps/cli@2 build          # インストーラーを作る
cargo run --release -p kinko --features tauri/custom-protocol   # そのまま起動する
cargo test --release -p kinko-engine --lib # エンジンのテスト (数分)
```

GitHub の Actions で `build` を手動実行すると、macOS 用の dmg と Windows 用のインストーラーを作ります。署名の準備をしていない場合は、どちらも開発元の署名がなく、初回起動時に OS の警告が出ます ([準備のしかた](signing.md))。版を公開する時の手順も、同じページにあります。

## 構成

| 場所 | 内容 |
|---|---|
| `engine/` | 計算エンジンと対戦の進行 (Rust) |
| `src-tauri/` | デスクトップアプリの枠 (Tauri) |
| `ui/` | 画面 (HTML / CSS / JavaScript、ビルド不要) |
| `docs/` | 精度、ビルド、アプリの署名の準備 |

## 言葉

画面の言葉は日本語が原文で、`ui/*.js` の中に `tr('…')` の形でそのまま書きます。ほかの言語の訳は `ui/lang/<言語>.json` にあり、原文をキーにして引きます。計算側 (`engine/`、`src-tauri/`) は日本語の文を返し、画面に出す時に `engine` の型へ当てはめて訳します。くわしい書き方は `ui/i18n.js` の初めにあります。

```sh
node scripts/lang.mjs         # 訳の抜け、余り、差し込みの違いを調べる
node scripts/lang.mjs keys    # 原文の一覧と、使っている場所を出す
```

原文を足したり直したりしたら、どの言語の訳も直します。計算側の文を直した時は、前の言い方を `ui/i18n.js` の `before` に残します。前の版の対戦の記録には、前の言い方の文が入っているためです。言語を足すには、`ui/lang/` に JSON を 1 つ作り、`ui/i18n.js` の `LANGS`、`ui/style.css` の字体、`src-tauri/tauri.conf.json` のインストーラーの言語、`src-tauri/Info.plist` に加えます。[CHANGELOG.md](../CHANGELOG.md) は、日本語の後に `### English` のように言語の名前の見出しを付けて続けると、「アプリの更新」で使っている言語の分が出ます。

## データの作り直し

- `engine/data/eq169.bin`: 169 種類どうしの正確な勝率表。`cargo run --release -p kinko-engine --bin gen_equity -- engine/data/eq169.bin` で作り直せます。
- `engine/data/share.bin`: 56 の局面を、それぞれ代表的なフロップ 24〜36 種類で、自前のソルバーで解き、各ハンドがポットの何割を取れたかを測った値。プリフロップの計算に使います。
- `engine/data/flops/`: よく出る場面のフロップを解いた答え。プリフロップの計算を変えた時は `cargo run --release -p kinko-engine --bin bake -- solve <作業フォルダ> BTN-BB 8` で解き直し (1 つの場面に 1 時間ほど、途中で止めても続きから)、`bake -- pack <作業フォルダ> BTN-BB …` でまとめ直します。
- `engine/data/levels.json`: 相手の強さの段階ごとの打ち方。作り方は[精度と限界](accuracy.md#相手の強さ)にあります。
- `ui/exam.json`: 実力テストの問題。`engine/examples/exam.rs` で解いた場面を、`scripts/exam.py` で 5 組に分けたものです。
- `src-tauri/THIRD-PARTY-NOTICES.txt`: 組み込んでいるライブラリのライセンス。`python scripts/notices.py` で作り直します。
