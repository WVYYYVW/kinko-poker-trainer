# KINKO

[日本語](README.md)

KINKO is a Windows and macOS app for learning no-limit hold'em by playing against virtual opponents. Each of your decisions is compared with an equilibrium strategy and graded, and the app explains the reason in words. It is free, needs no account and uses no server. All calculation runs on your own computer.

The app is available in English, Japanese, Simplified Chinese, Traditional Chinese and Korean. Choose the language at the bottom left of the window.

![The play screen. A call is graded “Inaccuracy −0.65BB, correct: Raise 18.7”, and the reasons are written on the right](docs/images/en/play.png)

## Download

**[Download the latest version](https://github.com/WVYYYVW/kinko-poker-trainer/releases/latest)**

| OS | File to choose | The first time you open it |
|---|---|---|
| Windows | The one ending in `setup.exe` | If you see “Windows protected your PC”, choose “More info” → “Run anyway” |
| macOS 13.3 or later (Apple silicon / Intel) | The one ending in `.dmg` | Move it to Applications and open it. If it is blocked, go to System Settings → Privacy & Security → “Open Anyway” |

The current version has no developer signature, so the OS shows a warning the first time. Signing for the Windows version is being prepared ([Code signing policy](#code-signing-policy)).

From 0.1.5 on, you can check for a new version and install it under “App updates” on the left. Your records and settings are kept. The changes are listed in [CHANGELOG.md](CHANGELOG.md).

Most online poker sites forbid using a tool like this while you play. Use it for study.

## What you can do

### Play, and find out why

- **Ring games, sit & gos and tournaments**, from preflop to the river. You can limp, and bet or raise any amount.
- **Grades and reasons**: for each decision you see the value you lost, the correct play, why it is correct, and what to do next time. The reasons are built only from things the app has checked with numbers. When it can't narrow them down to one, it says so. You can see grades after every action or all together at the end of the hand.
- **Opponent skill**: choose from Beginner, Novice, Intermediate, Advanced, Pro and equilibrium play. The levels are based on how people actually played in about 21.6 million hands of public records. Each opponent keeps the same number for the whole match, so you can learn their habits one by one and adjust.
- **Challenge mode**: play to the end without seeing any grades, then get an overall grade from S to E, what to fix next, and a review of every hand.
- **Match history and rewind**: step through any hand and replay it from the point you choose.
- **Your own pace**: set the animation speed, and how many seconds to wait before the next hand starts by itself.
- **Saved formats**: there are presets such as short tournaments and deep-stacked ring games, and you can save your own settings under a name.

### On a table or in a log

Switch between the table and the log with the button at the top of the screen or the V key. In the log, columns are seats and rows are time, and earlier hands stay on screen one line each. You can also type commands such as `c`, `f`, `7.5`, `x3` and `50%`.

![The log view. The actions of earlier hands and the current hand are listed in order, one column per seat](docs/images/en/log.png)

### Study and practice

- **Lessons**: from hand rankings to advanced ideas, with diagrams and questions calculated by the engine.
- **Stats & review**: adds up your losses by type of spot, and brings back the decisions you got wrong after a few days.
- **Skill test**: 40 questions solved in advance, so you can compare your score with your earlier ones.
- **Preflop charts**: calculated for the number of players, stack, ante and so on that you choose, with practice questions.
- **Solver**: solve any spot from the flop on, and look at the strategy for each hand or each next card.
- **Ask Claude**: copy the data of a spot and ask Claude to explain it.

![A preflop chart. The hands UTG opens are colored, and the value of the selected hand is shown on the right](docs/images/en/preflop.png)

## How accurate is it?

- **After the flop (2 players)**: each spot is solved on the fly, and the remaining error is measured and shown. Compared with GTO Wizard's published articles under matching conditions, the share of hands folded on the flop differs by 2 points on average, and the split between betting and checking by 7 points on average.
- **Preflop**: an approximation that lets at most 2 players enter. The share of hands folded differs by 2 points on average in cash games, and by 3–7 points on average in tournaments with antes (compared with published values for 9-player tables; the shorter the stack, the larger the difference).
- **Pots with 3 or more players**: graded, but less certain than with 2 players.

When the difference is smaller than the calculation error, the decision is marked “Undecided” and doesn't count toward your stats. The exact conditions, and what has not been checked, are in [Accuracy and limits](docs/accuracy.md) (in Japanese).

KINKO is an independent app and is not affiliated with GTO Wizard.

## Code signing policy

We plan to apply for SignPath Foundation's free code signing for the Windows version. Versions released before approval are not signed. Versions released after approval will be signed under this policy.

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org)

- Committers and reviewers: [WVYYYVW](https://github.com/WVYYYVW)
- Approvers: [WVYYYVW](https://github.com/WVYYYVW)

Only files built by GitHub Actions from the source in this repository are signed. For each release, an approver checks the contents before signing.

### Privacy policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

Match records and settings are stored only on your computer. When you ask for a check or an update under “App updates”, the app connects to the GitHub releases page. It does not send your records or settings. The automatic check at startup runs only if you turn it on. The app opens claude.ai in your browser only when you press “Copy and open Claude”. The data of the spot goes to your clipboard, and nothing leaves your computer until you paste and send it. The app uses the operating system's WebView to draw its screens (Microsoft Edge WebView2 on Windows). If WebView2 is missing on Windows, the installer downloads it from Microsoft ([Microsoft Privacy Statement](https://privacy.microsoft.com/privacystatement)).

## Uninstalling

- **Windows**: uninstall KINKO from Settings → Apps → Installed apps. You can choose whether to delete your match records too.
- **macOS**: move the app to the Trash. To delete your records as well, also delete `~/Library/WebKit/app.kinko.trainer`.

## Development

The engine is written in Rust, the screens in HTML / CSS / JavaScript, and the app shell uses [Tauri](https://tauri.app/). How to build it, the folder structure, how to rebuild the data and how to add a language are described in [docs/development.md](docs/development.md) (in Japanese). Please report bugs and requests in [Issues](https://github.com/WVYYYVW/kinko-poker-trainer/issues). English is welcome.

### Public projects we learned from

To speed up the calculation, we studied the methods and checks of these public solvers. No code or data was taken from them.

- [GTOpen](https://github.com/MatthewPDingle/GTOpen) (Apache-2.0), [OpenSolver](https://github.com/weston/OpenSolver) (MIT), [noambrown/poker_solver](https://github.com/noambrown/poker_solver) (MIT), [DCFR-SOLVER](https://github.com/exinori/DCFR-SOLVER) (MIT)
- [postflop-solver](https://github.com/b-inary/postflop-solver) and [TexasSolver](https://github.com/bupticybee/TexasSolver) (both AGPL-3.0; we only used the ideas)

### Data source

Statistics on opponent skill: Juho Kim et al., “[Poker Hand Histories](https://zenodo.org/records/13997158)” ([paper](https://arxiv.org/abs/2312.11753), CC BY 4.0). Only aggregated numbers are included.

## License

[MIT License](LICENSE). The licenses of bundled libraries are in [THIRD-PARTY-NOTICES.txt](src-tauri/THIRD-PARTY-NOTICES.txt).
