# KINKO

ノーリミットホールデムを、仮想の相手と対戦しながら学ぶ Windows / macOS アプリです。1 手ごとに均衡戦略と比べて採点し、「なぜそうなるか」を言葉で説明します。無料で、アカウントもサーバーも使いません。計算はすべて手元の PC で行います。

**[English](README.en.md)** — *KINKO is a free, open source desktop app (Windows / macOS) for learning no-limit hold'em equilibrium strategy: play full hands against virtual opponents, get every decision graded by a built-in solver, and read why. No real money, no accounts, no servers. Available in English, Japanese, Chinese and Korean.*

画面は、日本語・英語・中国語 (簡体字と繁体字)・韓国語で使えます。左下の欄で切り替えます。

![対戦画面。チェックした判断に「不正確 −0.74BB、正解はベット 8.3」と採点が付き、右側に理由が文章で出ている](docs/images/play.png)

## ダウンロード

**[最新版をダウンロード](https://github.com/WVYYYVW/kinko-poker-trainer/releases/latest)**

| OS | 選ぶファイル | 初めて開く時 |
|---|---|---|
| Windows | `setup.exe` で終わるもの | 「Windows によって PC が保護されました」と出たら、「詳細情報」→「実行」 |
| macOS 13.3 以降 (Apple シリコン / Intel) | `.dmg` で終わるもの | 「アプリケーション」に入れて開き、止められたら「システム設定」→「プライバシーとセキュリティ」→「このまま開く」 |

今の版には開発元の署名がないため、初回だけ OS の警告が出ます。Windows 版は署名の準備を進めています ([Code signing policy](#code-signing-policy))。

0.1.5 からは、左の「アプリの更新」で新しい版を確かめ、そのまま入れ替えられます。記録と設定は残ります。変わったことは [CHANGELOG.md](CHANGELOG.md) にあります。

オンラインポーカーのプレイ中に使うことは、多くのサイトで禁止されています。学習用に使ってください。

## できること

### 対戦して、理由まで知る

- **リングゲーム、S&G、MTT** を、プリフロップからリバーまで打てます。リンプも、好きな額のベットやレイズもできます。
- **採点と理由**: 判断ごとに、失った価値、正解、なぜそうなるか、次はどう打つかを出します。理由の文は数値で確かめたことだけから作り、1 つに絞れない時は「絞れない」と書きます。採点は、操作のたびに見るか、ハンドの最後にまとめて見るかを選べます。
- **相手の強さ**: 初心者・初級者・中級者・上級者・プロ・均衡どおりから選べます。約 2,160 万ハンドの公開記録から数えた、実際の打ち方の傾向をもとにしています。相手には対戦を通して変わらない番号が付くので、1 人ずつの癖を覚えて対応できます。
- **実践モード**: 採点を見ずに決着まで打ち、最後に S〜E の評価、次に直すこと、全ハンドの振り返りを見ます。
- **記録と巻き戻し**: 1 手ずつ見返し、好きな場面から打ち直せます。
- **自分のテンポ**: 動きの速さのほか、ハンドが終わったら自動で次へ進むまでの秒数を選べます。
- **対戦形式の保存**: 短期決戦のトーナメントや深いスタックのリングなどのプリセットがあり、自分の設定にも名前を付けて保存できます。

### 卓でも、ログでも

画面の上のボタンか V キーで、卓とログを切り替えられます。ログは列が席、行が時間で、前のハンドも 1 行ずつ残ります。`c`、`f`、`7.5`、`x3`、`50%` のように打ち込んで操作することもできます。

![ログ表示。席ごとの列に、これまでのハンドと今のハンドの行動が時間の順に並んでいる](docs/images/log.png)

### 調べて、練習する

- **レッスン**: 役の強さから上級の考え方まで。図と、エンジンが計算した問題付きです。
- **成績と復習**: 場面ごとの損を集計し、間違えた判断を日を空けて出し直します。
- **実力テスト**: 前もって解いた 40 問で、前の自分と点を比べられます。
- **プリフロップ表**: 人数・スタック・アンティなどを変えて計算でき、表の練習問題もあります。
- **ソルバー**: フロップ以降の好きな局面を解き、手札や次のカードごとの打ち方を調べられます。
- **Claude への相談**: 局面のデータをコピーして、Claude に解説を頼めます。

![プリフロップ表。UTG が最初に参加するハンドが色分けされ、選んだハンドの価値が右に出ている](docs/images/preflop.png)

## どのくらい正確か

- **フロップ以降 (2 人)**: 毎回解いて、残った誤差を測って表示します。GTO Wizard の公開記事と条件をそろえて比べると、フロップで降りる割合の差は平均 2 ポイント、打つかチェックかの割合の差は平均 7 ポイントでした。
- **プリフロップ**: 参加者を 2 人までとした近似です。降りる割合の差は、キャッシュゲームで平均 2 ポイント、アンティのあるトーナメントで平均 3〜7 ポイントでした (トーナメントは 9 人卓の公開値との比較で、浅いほど差が大きい)。
- **3 人以上のポット**: 採点しますが、2 人の時より不確かです。

差が計算の誤差より小さい判断は「保留」とし、成績に数えません。くわしい条件と、確かめていないことは[精度と限界](docs/accuracy.md)にあります。

KINKO は独立したアプリで、GTO Wizard とは関係ありません。

## Code signing policy

Windows 版の署名は、SignPath Foundation の無料の署名を申請する予定です。承認されるまでの版には署名がありません。承認された後の版には、次の方針で署名します。

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org)

- Committers and reviewers: [WVYYYVW](https://github.com/WVYYYVW)
- Approvers: [WVYYYVW](https://github.com/WVYYYVW)

署名するのは、このリポジトリのソースから GitHub Actions で作ったファイルだけです。公開する版ごとに、承認する人が中身を確かめてから署名します。

### Privacy policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

対戦の記録と設定は、使っている PC の中だけに保存します。「アプリの更新」で確認や更新を頼んだ時は、GitHub のリリースのページにつなぎます。記録や設定は送りません。開いた時の自動の確認は、自分で入れた時だけ動きます。「コピーして Claude を開く」を押した時だけ、ブラウザーで claude.ai を開きます。局面のデータはクリップボードに入るだけで、貼り付けて送るまで外には出ません。画面の表示には OS の WebView (Windows では Microsoft Edge WebView2) を使います。Windows に WebView2 がない時は、インストーラーが Microsoft から取り寄せます ([Microsoft のプライバシーに関する声明](https://privacy.microsoft.com/ja-jp/privacystatement))。

## 消し方

- **Windows**: 「設定」→「アプリ」→「インストールされているアプリ」から KINKO をアンインストールします。対戦の記録も消すかどうかを選べます。
- **macOS**: アプリをゴミ箱に入れます。記録も消すなら、`~/Library/WebKit/app.kinko.trainer` も消します。

## 開発

計算エンジンは Rust、画面は HTML / CSS / JavaScript、アプリの枠は [Tauri](https://tauri.app/) です。ビルドのしかた、フォルダの構成、データの作り直し方は[ビルドと構成](docs/development.md)にあります。不具合や要望は [Issues](https://github.com/WVYYYVW/kinko-poker-trainer/issues) に書いてください。

### 参考にした公開プロジェクト

計算を速くする時に、次の公開ソルバーの方法や検証のしかたを参考にしました。コードやデータは取り込んでいません。

- [GTOpen](https://github.com/MatthewPDingle/GTOpen) (Apache-2.0)、[OpenSolver](https://github.com/weston/OpenSolver) (MIT)、[noambrown/poker_solver](https://github.com/noambrown/poker_solver) (MIT)、[DCFR-SOLVER](https://github.com/exinori/DCFR-SOLVER) (MIT)
- [postflop-solver](https://github.com/b-inary/postflop-solver) と [TexasSolver](https://github.com/bupticybee/TexasSolver) (どちらも AGPL-3.0。考え方だけを参考にしました)

### データの出典

相手の強さの統計: Juho Kim ほか「[Poker Hand Histories](https://zenodo.org/records/13997158)」([論文](https://arxiv.org/abs/2312.11753)、CC BY 4.0)。集計した数値だけを収録しています。

## ライセンス

[MIT ライセンス](LICENSE)です。組み込んでいるライブラリのライセンスは [THIRD-PARTY-NOTICES.txt](src-tauri/THIRD-PARTY-NOTICES.txt) にあります。
