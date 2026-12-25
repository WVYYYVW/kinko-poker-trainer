"""打ち方の数値だけから収支を予測し、その値で強さの段階に分け、段階の中を打ち方の近さで型に分ける。

使い方: python levels_tiers.py <habits の出力> <プロの記録の出力> <書き出す JSON>
入力は `cargo run --release -p kinko-engine --example habits -- <zip> <csv> handhq` と、同じ zip を `pluribus` で数えたもの。
"""
import sys, json, numpy as np
least, cuts, ks = 100, [-30, -12, 0], [3, 3, 3, 3]  # 最低ハンド数、予測した収支 (BB/100) の境目、段階ごとの型の数
h=open(sys.argv[1]).readline().strip().split(','); a=np.loadtxt(sys.argv[1],delimiter=',',skiprows=1,dtype=np.float32)
col=lambda n:[i for i,x in enumerate(h) if x==n or x.startswith(n+'.')]
a=a[a[:,h.index('hands')]>=least]; c=lambda n:a[:,col(n)].astype(float); hands=c('hands')[:,0]
def share(num,den,k):
    m=num.sum()/den.sum(); return (num+k*m)/(den+k)
F={}
F['vpip']=share(c('vpip')[:,0],hands,30); F['pfr']=share(c('pfr')[:,0],hands,30)
x=c('first'); F['limp']=share(x[:,1],x.sum(1),30)
x=c('vs_open')+c('vs_open_sb')+c('vs_open_bb'); F['call']=share(x[:,1],x.sum(1),30); F['three']=share(x[:,2],x.sum(1),40)
x=c('first'); y=c('first_btn'); e=x-y; F['seat']=share(y[:,1]+y[:,2],y.sum(1),40)-share(e[:,1]+e[:,2],e.sum(1),40)
x=c('face'); s=[x[:,i*12:i*12+12].reshape(-1,4,3).sum(1) for i in range(3)]
for i in range(3): F['fold%d'%i]=share(s[i][:,0],s[i].sum(1),20); F['raise%d'%i]=share(s[i][:,2],s[i].sum(1),20)
x=c('cbet')
for i in range(2): F['cbet%d'%i]=share(x[:,i*2+1],x[:,i*2]+x[:,i*2+1],15)
x=c('stab')+c('donk'); F['stab']=share(x[:,1::2].sum(1),x.sum(1),20)
F['wtsd']=share(c('showdowns')[:,0],c('flops')[:,0],30)
names=list(F); X=np.column_stack([F[n] for n in names]); Z=(X-X.mean(0))/X.std(0)
B=np.column_stack([np.ones(len(Z)),Z,Z**2]+[Z[:,i]*Z[:,j] for i,j in [(0,1),(0,2),(0,6),(1,3)]])
w=np.maximum(c('counted')[:,0],1); y=a[:,h.index('net')]/w*100
fold=np.random.default_rng(1).integers(0,5,len(y)); pred=np.zeros(len(y))
for k in range(5):
    t=fold!=k; A=B[t]*w[t,None]; pred[fold==k]=B[fold==k]@np.linalg.solve(B[t].T@A+np.eye(B.shape[1])*w[t].sum()*.002,A.T@np.clip(y[t],-400,400))
se=lambda ix: np.sqrt(a[ix,h.index('sq')].astype(float).sum()/w[ix].sum()/w[ix].sum())*100
tier=np.digitize(pred,cuts); out=[]
print('人',len(y),'ハンド',int(hands.sum()))
def stats(ix):
    t={}
    for n in dict.fromkeys(x.split('.')[0] for x in h): 
        if n not in('net','sq','name'): t[n]=a[np.ix_(ix,col(n))].astype(float).sum(0).tolist()
    t['bb100']=float(np.average(y[ix],weights=w[ix])); t['se']=float(se(ix)); t['people']=int(len(ix)); return t
def km(P,W,k):
    best=None
    for seed in range(8):
        r=np.random.default_rng(seed); C=P[r.choice(len(P),k,p=W/W.sum(),replace=False)]
        for _ in range(60):
            g=((P[:,None]-C[None])**2).sum(2).argmin(1); N=np.array([np.average(P[g==j],axis=0,weights=W[g==j]) if (g==j).any() else C[j] for j in range(k)])
            if np.allclose(N,C): break
            C=N
        s=(W*((P-C[g])**2).sum(1)).sum()
        if best is None or s<best[0]: best=(s,g)
    return best[1]
use=[names.index(n) for n in ['vpip','pfr','limp','call','fold0','fold1','fold2','stab','cbet0','wtsd']]
for q in range(len(cuts)+1):
    ix=np.where(tier==q)[0]; st=a[np.ix_(ix,col('stake'))].sum(0); st=st/st.sum()*100
    print('== 段階',q,'人 %d ハンド %d 予測 %.1f 実際 %.1f ± %.1f'%(len(ix),hands[ix].sum(),np.average(pred[ix],weights=w[ix]),np.average(y[ix],weights=w[ix]),se(ix)),'レート',np.round(st).astype(int))
    g=km(Z[np.ix_(ix,use)],np.minimum(hands[ix],1000),ks[q]) if ks[q]>1 else np.zeros(len(ix),int); types=[]
    for j in np.argsort([-hands[ix[g==j]].sum() for j in range(ks[q])]):
        k=ix[g==j]; m=lambda n:np.average(F[n][k],weights=hands[k])*100
        print('   型 %4.0f%% 実際 %6.1f ±%4.1f |'%(hands[k].sum()/hands[ix].sum()*100,np.average(y[k],weights=w[k]),se(k)),' '.join('%s %4.1f'%(n,m(n)) for n in names)); types.append(stats(k)|{'share':float(hands[k].sum()/hands[ix].sum())})
    out.append({'all':stats(ix),'types':types})
res={'pool':stats(np.arange(len(y)))|{'name':'pool'},'tiers':[x['all'] for x in out],'types':[t|{'name':'%d-%d'%(i,j),'tier':i} for i,x in enumerate(out) for j,t in enumerate(x['types'])]}
# プロ: 全員の手札が公開されている、プロと AI の 6 人戦から人間だけ
b=[x.split(',') for x in open(sys.argv[2]).read().split()]; k=b[0]; rows=np.array([[float(z) for z in r[1:]] for r in b[1:] if r[0]!='Pluribus']); k=k[1:]
t={}
for n in dict.fromkeys(x.split('.')[0] for x in k):
    if n not in('net','sq'): t[n]=rows[:,[i for i,x in enumerate(k) if x==n or x.startswith(n+'.')]].sum(0).tolist()
m=t['counted'][0]; t|={'bb100':float(rows[:,k.index('net')].sum()/m*100),'se':float((rows[:,k.index('sq')].sum()/m/m)**.5*100),'people':len(rows)}
res['tiers'].append(t); res['types'].append(t|{'name':'pro','tier':len(cuts)+1,'same':True,'share':1.0})
json.dump(res,open(sys.argv[3],'w'))
