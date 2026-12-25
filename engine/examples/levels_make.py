"""段階ごとの統計、census で決めた数値、説明文をまとめて、アプリに入れる levels.json を作る。

使い方: python levels_make.py <levels_tiers の出力> <census の出力> levels_text.json ../data/levels.json
"""
import json, sys
goal, fit, text = [json.load(open(x, encoding='utf8')) for x in sys.argv[1:4]]
fit = {t['name']: t for t in fit['types']}
def stats(t):
    H=t['hands'][0]; r=lambda v,k:round(100*v[k]/max(1,sum(v)),1); f=t['face']; o=[a+b+c for a,b,c in zip(t['vs_open'],t['vs_open_sb'],t['vs_open_bb'])]
    return dict(vpip=round(100*t['vpip'][0]/H,1),pfr=round(100*t['pfr'][0]/H,1),limp=r(t['first'],1),fold_pre=r(o,0),fold=[r([sum(f[s*12+b*3+k] for b in range(4)) for k in range(3)],0) for s in range(3)],cbet=r(t['cbet'][:2],1),donk=r(t['donk'][:2],1),wtsd=round(100*t['showdowns'][0]/t['flops'][0],1),win=round(t['bb100'],1),err=round(t['se'],1),people=t['people'],hands=int(H))
rnd=lambda x:[rnd(y) for y in x] if isinstance(x,list) else round(x,4)
total=sum(t['hands'][0] for t,w in zip(goal['tiers'],text) if not w.get('apart')); out=[]
for i,w in enumerate(text):
    ks=[t for t in goal['types'] if t['tier']==i]; st=goal['tiers'][i]; n=sum(t['hands'][0] for t in ks)
    kinds=[dict(id='%s-%d'%(w['id'],j+1),kind=k['kind'],about=k['about'],share=round(t['hands'][0]/n,3),stats=stats(t),habit={a:rnd(b) for a,b in fit[t['name']]['habit'].items()}) for j,(t,k) in enumerate(zip(ks,w['kinds']))]
    assert len(ks)==len(w['kinds']),(i,len(ks))
    out.append(dict(id=w['id'],name=w['name'],about=w['about'],stats=stats(st),share=round(st['hands'][0]/total,3) if not w.get('apart') else 0.0,kinds=kinds))
json.dump(out,open(sys.argv[4],'w',encoding='utf8'),ensure_ascii=False,indent=1)
