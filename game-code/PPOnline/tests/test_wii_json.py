"""The JSON reader and writer (source/wii/json.cpp) against Python's, with truncated, random and hostile text."""
import ctypes as c,json,random,sys
from pathlib import Path
sys.path.insert(0,str(Path(__file__).parent/"host")); from build import dll
L=dll("json",r'''
#include "wii/json.h"
using namespace wii;
EXPORT int check(const char* s,unsigned n) { Json r; return parseJson(s,n,r); }
EXPORT int get(const char* s,unsigned n,const char* path,char* out,unsigned cap,long long* num) {   // path: a/b/2
    Json r; if(!parseJson(s,n,r)) return -1;
    char k[64];
    while(*path) { unsigned i=0; while(*path && *path!='/' && i<63) k[i++]=*path++; k[i]=0; if(*path) ++path;
        if(r.array()) { unsigned want=0; for(char* q=k;*q;++q) want=want*10+(*q-'0'); Json e=r.first(); while(want-- && e) e=r.next(e); r=e; } else r=r.at(k); if(!r) return 0; }
    if(r.string()) { r.text(out,cap); return 1; }
    if(r.isFlag()) { *num=r.flag(); return 2; }
    if(r.null()) return 3;
    if(r.object()) return 4;
    if(r.array()) { *num=r.size(); return 5; }
    return r.number(-9000000000000000ll,9000000000000000ll,*num)?6:7;
}
EXPORT int real(const char* s,unsigned n,double* d) { Json r; return parseJson(s,n,r) && r.decimal(*d); }
EXPORT unsigned quote(const char* s,char* out,unsigned cap) { JsonOut o(out,cap); o.open('{').key("k").text(s).key("n").num(-12345678901234ll).key("z").num(0).close('}'); return o.ok()?o.n:0; }
EXPORT void units(const char* s,unsigned short* d,unsigned n) { toUnits(d,n,s); }
EXPORT void lines(const char* s,unsigned short* d,unsigned n) { toUnits(d,n,s,true); }
''',["source/wii/json.cpp"])
L.get.argtypes=[c.c_char_p,c.c_uint,c.c_char_p,c.c_char_p,c.c_uint,c.POINTER(c.c_longlong)]
def check(b): return bool(L.check(b,len(b)))
def get(b,path,cap=4096):
    out=c.create_string_buffer(b"#"*cap,cap); n=c.c_longlong(); k=L.get(b,len(b),path.encode(),out,cap,c.byref(n)); return k,(out.value.decode() if k==1 else n.value)
rng=random.Random(7)
def value(d=0):
    k=rng.randrange(8 if d<5 else 5)
    if k==0: return rng.choice([True,False,None])
    if k==1: return rng.randrange(-10**9,10**12)
    if k in (2,3,4): return ''.join(rng.choice('ab "\\/{}[],:\u00e9\u3042\U0001f600#1') for _ in range(rng.randrange(9)))
    if k==5: return [value(d+1) for _ in range(rng.randrange(5))]
    return {f'k{i}' if rng.random()<.8 else 'x"y': value(d+1) for i in range(rng.randrange(6))}
def walk(v,path=''):
    yield path,v
    if isinstance(v,dict):
        for k,x in v.items():
            if '"' not in k: yield from walk(x,(path+'/'+k).strip('/'))
    if isinstance(v,list):
        for i,x in enumerate(v): yield from walk(x,(path+'/'+str(i)).strip('/'))
reads=0
for i in range(1500):
    v=value(); b=json.dumps(v,ensure_ascii=bool(i&1),indent=i%3 or None).encode(); assert check(b),b
    for path,x in walk(v):
        k,g=get(b,path) if path else (None,None); reads+=1
        if not path: continue
        want={bool:2,type(None):3,dict:4,list:5,int:6,str:1}[type(x)]; assert k==want,(b,path,k,x)
        if want==1: assert g==x,(g,x)
        elif want in (2,6): assert g==int(x)
        elif want==5: assert g==len(x)
    for cut in range(0,len(b),max(1,len(b)//23)):
        t=b[:cut]; ok=True
        try: json.loads(t)
        except Exception: ok=False
        assert check(t)==ok,(t,ok)
        get(t,'k0/k1/2')
    if len(b)>2:
        for _ in range(20):
            t=bytearray(b); t[rng.randrange(len(t))]=rng.randrange(256); t=bytes(t); r=check(t); get(t,'k0/k1/2')
            try: json.loads(t.decode('utf8')); ok=b'NaN' not in t and b'Infinity' not in t
            except Exception: ok=None
            if ok is not None: assert r==ok,t
for _ in range(30000): t=bytes(rng.choice(b'{}[]",:\\u0123456789abcdeftrunl -.E\x00\x80\xff') for _ in range(rng.randrange(40))); check(t); get(t,'a/1')
assert check(b'['*16+b']'*16) and not check(b'['*17+b']'*17) and not check(b'['*100000)
assert not check(b'') and not check(b'{"a":01}') and not check(b'"\x01"') and not check(b'{"a":1,}') and not check(b'1 2')
assert get(b'{"a":1,"a":2}','a')==(6,2) and get(b'{"a":3.0}','a')==(6,3) and get(b'{"a":3.5}','a')[0]==7 and get(b'{"a":99999999999999999999}','a')[0]==7
for s,w in ((b'"\\ud83d\\ude00x"','\U0001f600x'),(b'"\\ud83dx"','\ufffdx'),(b'"a\\u0000\\n\\u202eb"','a\u202eb'),(b'"\xff\xc0\xafz"','\ufffd\ufffd\ufffdz'),(b'"\xed\xa0\x80"','\ufffd'),(b'"\xe3\x81"','\ufffd\ufffd')):
    k,g=get(b'{"a":'+s+b'}','a'); assert k==1 and g==w,(s,g,w)
for cap in range(1,12): k,g=get('{"a":"あい\U0001f600z"}'.encode(),'a',cap); g.encode(); assert len(g.encode())<cap and 'あい\U0001f600z'.startswith(g)
d=c.c_double()
for s in ('1.0','0.5','-2.25','1e3','12.5E-1','0'): assert L.real(s.encode(),len(s),c.byref(d)) and abs(d.value-float(s))<1e-9
assert not L.real(b'1e999',5,c.byref(d)) and not L.real(b'"1"',3,c.byref(d))
out=c.create_string_buffer(400)
for s in ('plain','q"\\\x01\n','あ\U0001f600'):
    n=L.quote(s.encode(),out,400); assert json.loads(out.value)==dict(k=s,n=-12345678901234,z=0)
    for cap in range(0,n+1): assert not L.quote(s.encode(),out,cap)
    assert L.quote(s.encode(),out,n+1)==n
u=(c.c_ushort*6)()
for s,w in (('abcdefgh','abcde'),('あ\U0001f600b','あ?b'),('a\u202eb','a?b')): L.units(s.encode(),u,6); assert ''.join(chr(x) for x in u if x)==w and u[5]==0
for f,w in ((L.units,'a?b?'),(L.lines,'a\nb?')): f(b'a\nb\t',u,6); assert ''.join(chr(x) for x in u if x)==w
print('PASS JSON:',reads,'values read as Python does; truncated, mutated and random text refused or bounded; writer bounds and escapes')
