"""Match rules (source/wii/rules.cpp): what mm sends, the PC client's limits and texts, and the way back."""
import ctypes as c,json,random,sys
from pathlib import Path
sys.path.insert(0,str(Path(__file__).parent/"host")); from build import dll
L=dll("rules",r'''
#include "wii/rules.h"
using namespace wii;
EXPORT unsigned size() { return sizeof(MatchRules); }
EXPORT int read(const char* s,unsigned n,unsigned char* out,char* text) { Json r; if(!parseJson(s,n,r)) return -1;
    const char* e=readRules(r,*(MatchRules*)out); text[0]=0; if(e) copyText(text,100,e); return e?0:((MatchRules*)out)->valid()?1:2; }
EXPORT unsigned write(unsigned char* in,char* out,unsigned cap) { MatchRules r=*(MatchRules*)in; if(!checkRules(r)) return 0; JsonOut o(out,cap); writeRules(o,r); return o.ok()?o.n:1; }
''',["source/wii/rules.cpp","source/wii/json.cpp"])
def read(o):
    b=(o if isinstance(o,bytes) else json.dumps(o).encode()); buf=c.create_string_buffer(L.size()); t=c.create_string_buffer(100); return L.read(b,len(b),buf,t),buf.raw,t.value.decode()
BASE=dict(style="stock",stocks=4,timeMinutes=8,damageRatio=1.0,teamAttack=True,pause="normal",itemFrequency=0,itemSwitch=[0,4,0,0,0,0,0,0],hazards=False,autoLCancel=False,inputAssist=False)
ROWS=dict(stamina=("300","stamina"),size=("mega","mini"),attack=("element","regen"),body=("metal","clear"),status=("turbo","bunny"),gravity=("light","heavy"),speed=("wild","fast"),other=("meter","all-star"))
k,b,t=read(dict(rules=BASE,x=1)); assert k==1 and b[:20]==bytes([1,1,4,8,10,1,1,0,0,4,0,0,0,0,0,0,0,0,0,0]) and b[40]==1 and not any(b[32:40])
assert read({})[0]==2 and read(dict(rules=None))[0]==2 and read(dict(rules={}))[1][9]==6
INV,UNK="Invalid rules from the server.","Update to play with these rules."
for change,text in ((dict(style="lives"),INV),(dict(style=1),INV),(dict(stocks=0),INV),(dict(stocks=100),INV),(dict(stocks="4"),INV),(dict(stocks=1.5),INV),(dict(timeMinutes=-1),INV),
    (dict(style="coin",timeMinutes=0),INV),(dict(damageRatio=0.4),INV),(dict(damageRatio=2.1),INV),(dict(damageRatio=1.05),INV),(dict(damageRatio="1"),INV),(dict(pause="off"),INV),(dict(itemFrequency=7),INV),
    (dict(itemSwitch=[0]*7),INV),(dict(itemSwitch=[0]*7+[256]),INV),(dict(hazards=1),INV),(dict(hazardStages=[1]*2),INV),(dict(hazardStages=list(range(1,10))),INV),(dict(hazardStages=[0]),INV),
    (dict(special=3),INV),(dict(special=dict(weather="rain")),UNK),(dict(special=dict(size="huge")),UNK),(dict(special=dict(size=2)),INV),(dict(staminaType=3),INV),(dict(staminaType=6),INV),(dict(newRule=1),UNK),({'a"b':1},UNK)):
    k,b,t=read(dict(rules={**BASE,**change})); assert (k,t)==(0,text) and not any(b),(change,k,t)
rng=random.Random(3); out=c.create_string_buffer(2000)
for _ in range(4000):
    r=dict(style=rng.choice(["time","stock","coin"]),stocks=rng.randint(1,99),timeMinutes=rng.randint(1,99),damageRatio=rng.randint(5,20)/10,teamAttack=rng.random()<.5,pause=rng.choice(["normal","hold"]),
        itemFrequency=rng.randint(0,6),itemSwitch=[rng.randrange(256) for _ in range(8)],hazards=rng.random()<.5,autoLCancel=rng.random()<.5,inputAssist=rng.random()<.5)
    if rng.random()<.4: r["stockControl"]=True
    if rng.random()<.4: r["scoreDisplay"]=True
    if rng.random()<.4: r["damageGauge"]=False
    if rng.random()<.4: r["mkStageClause"]=True
    if rng.random()<.4: r["icsFdClause"]=True
    if rng.random()<.4: r["ledgeGrabLimit"]=rng.randint(1,255)
    if rng.random()<.5: r["hazardStages"]=rng.sample(range(1,256),rng.randint(1,8))
    sp={k:rng.choice(v) for k,v in ROWS.items() if rng.random()<.4}
    if sp: r["special"]=sp
    if sp.get("stamina")=="stamina" and rng.random()<.7: r["staminaType"]=rng.randint(2,5)
    k,b,t=read(dict(rules=r)); assert k==1,(r,t)
    n=L.write(b,out,2000); back=json.loads(out.value); assert n==len(out.value) and back==r,(r,back)
    assert L.write(b,out,n)==1
    for i in (0,1,2,3,4,5,7,16,40,43,44):
        x=bytearray(b); x[i]=200; assert not L.write(bytes(x),out,2000)
text=json.dumps(dict(rules={**BASE,"special":{"stamina":"stamina"},"hazardStages":[1,2]})).encode()
for cut in range(len(text)): assert read(text[:cut])[0]==-1
for _ in range(60000):
    x=bytearray(text)
    for _ in range(rng.randint(1,3)): x[rng.randrange(len(x))]=rng.choice(b'{}[]",:0123456789abtrue\\ ')
    read(bytes(x))
print("PASS rules: defaults, 28 refusals with the PC's texts, 4000 round trips, truncated and 60000 mutated texts")
