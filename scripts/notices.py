"""アプリに組み込むライブラリのライセンス文を集めて src-tauri/THIRD-PARTY-NOTICES.txt を作る。

使い方 (リポジトリの一番上で): python scripts/notices.py
Cargo.lock を変えた時に作り直す。
"""
import json, os, subprocess

SHIPPED = ["x86_64-pc-windows-msvc", "aarch64-apple-darwin", "x86_64-apple-darwin"]
NAMES = ("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")


def shipped(target):
    """その OS のアプリに入るライブラリ。ビルドの時だけ使うものは除く"""
    out = subprocess.run(["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target], check=True, capture_output=True).stdout
    meta = json.loads(out)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    todo, found = [i for i, p in packages.items() if p["name"] == "kinko"], {}
    while todo:
        i = todo.pop()
        if i in found:
            continue
        found[i] = packages[i]
        for dep in nodes[i]["deps"]:
            macro = any(t["kind"] == ["proc-macro"] for t in packages[dep["pkg"]]["targets"])
            if not macro and any(k["kind"] is None for k in dep["dep_kinds"]):
                todo.append(dep["pkg"])
    return {i: p for i, p in found.items() if p["source"]}


crates = {}
for target in SHIPPED:
    crates.update(shipped(target))
texts, lines = {}, []
for p in sorted(crates.values(), key=lambda p: (p["name"], p["version"])):
    folder = os.path.dirname(p["manifest_path"])
    files = sorted(f for f in os.listdir(folder) if f.upper().startswith(NAMES) and os.path.isfile(os.path.join(folder, f)))
    name = f"{p['name']} {p['version']}"
    lines.append(f"{name}  {p['license']}  https://crates.io/crates/{p['name']}/{p['version']}")
    if not files:
        lines[-1] += f"  (no licence file in the package; authors: {', '.join(p['authors']) or p['repository']})"
    for f in files:
        with open(os.path.join(folder, f), encoding="utf-8", errors="replace") as h:
            texts.setdefault("\n".join(l.rstrip() for l in h.read().strip().splitlines()), []).append(name)
with open("src-tauri/THIRD-PARTY-NOTICES.txt", "w", encoding="utf-8", newline="\n") as h:
    h.write("KINKO includes the following open source libraries. Their source code is available at the addresses below.\n\n")
    h.write("\n".join(lines) + "\n")
    for text, users in texts.items():
        h.write("\n" + "=" * 80 + "\n" + ", ".join(users) + "\n" + "-" * 80 + "\n" + text + "\n")
print(len(crates), "libraries,", len(texts), "licence texts")
