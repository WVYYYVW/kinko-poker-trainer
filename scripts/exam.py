"""実力テストの問題を、難しさの揃った 5 組に分けて ui/exam.json に書き出す。
使い方: python scripts/exam.py 問題.jsonl ui/exam.json"""
import json, sys

# フロップで先に打つかどうかは、どちらでも損得の差がほとんどない場面が多いので、少なくする
FORMS, TAKE = 5, {"rfi": 5, "vs_open": 7, "vs_3bet": 4, "flop:first": 1, "flop:facing": 5, "turn:first": 5, "turn:facing": 5, "river:first": 4, "river:facing": 4}


def cut(x, n=2):
    if isinstance(x, float):
        v = round(x, n)
        return int(v) if v == int(v) else v
    if isinstance(x, list):
        return [cut(y, n) for y in x]
    if isinstance(x, dict):
        return {k: cut(v, n) for k, v in x.items()}
    return x


def share(loss, pot):
    return min(1, loss / max(1, pot))


def hard(d):
    """でたらめに選んだ時の平均の損 (採点と同じ物差し)"""
    c, best = d["r"]["choices"], max(x["ev"] for x in d["r"]["choices"])
    return sum(share(best - x["ev"], d["r"]["pot"]) for x in c) / len(c)


def steady(d):
    """均衡でよく使う手なのに EV がはっきり低い、という食い違いがない問題か。めったに来ない場面では、1 つの手だけ計算が粗く残ることがある"""
    r = d["r"]
    top = max(x["ev"] for x in r["choices"])
    near = max((r.get("accuracy") or 0) / 50, 0.01 if r["street"] == "preflop" else 0.0025) * r["pot"]
    return all(top - x["ev"] <= near for x in r["choices"] if x["freq"] >= 0.25)


def slim(d):
    r, v = d["r"], d["view"]
    r = {k: x for k, x in r.items() if k not in ("prompt", "spot", "foe", "exploit", "loss", "grade", "chosen", "usual")}
    f, w = r["facts"], r["range"]
    f["evs"] = [x if w[i % 169] > 0.005 else 0 for i, x in enumerate(f["evs"])]
    v = {k: x for k, x in v.items() if k not in ("records", "save", "result", "decision", "loose", "odds")}
    v["seats"] = [{k: x for k, x in s.items() if k != "stats"} for s in v["seats"]]
    return {"k": d["k"], "view": cut(v, 3), "r": cut({**r, "facts": f})}


pool = [json.loads(l) for l in open(sys.argv[1], encoding="utf8") if l.strip()]
pool = [d for d in pool if steady(d)]
forms = [[] for _ in range(FORMS)]
for k, n in TAKE.items():
    v = sorted((d for d in pool if d["k"] == k), key=hard)
    assert len(v) >= n * FORMS, f"{k} は {len(v)} 問しかない (必要 {n * FORMS})"
    # 難しさの近い 5 問ずつの束を作り、束から 1 問ずつ、合計が一番少ない組から順に大きい問題を渡す
    step = len(v) / (n * FORMS)
    v = [v[int(i * step)] for i in range(n * FORMS)]
    for i in range(n):
        band = v[i * FORMS : (i + 1) * FORMS]
        for f, d in zip(sorted(forms, key=lambda f: sum(map(hard, f))), reversed(band)):
            f.append(d)
order = list(TAKE)
for f in forms:
    f.sort(key=lambda d: order.index(d["k"]))
    print(len(f), "問、でたらめの平均の損", round(sum(map(hard, f)) / len(f), 4))
text = json.dumps([[slim(d) for d in f] for f in forms], ensure_ascii=False, separators=(",", ":"))
open(sys.argv[2], "w", encoding="utf8", newline="\n").write(text)
print(f"{len(text.encode()) / 1e6:.2f} MB")
