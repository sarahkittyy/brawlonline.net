"""The console's replays (source/wii/replay_tape.cpp): what a match leaves in memory, and the .brep it becomes, read back
with the harness's reader. With `python test_wii_replay.py <folder or .brep>...` the same with real games, and their sizes."""
import ctypes as c,json,random,sys,tempfile,zlib
from pathlib import Path
HERE=Path(__file__).resolve().parent
sys.path.insert(0,str(HERE/"host")); from build import dll
sys.path.insert(0,str(HERE.parents[2]/"harness")); from ppharness import replay
L=dll("replay",r'''
#include "wii/replay_tape.h"
using namespace wii;
static ReplayTape tape;
static unsigned char* out; static unsigned at,room,refuse;
static bool sink(void*,const void* d,unsigned n) { if(at+n>room || at+n>refuse) return false; for(unsigned i=0;i<n;++i) out[at++]=((const unsigned char*)d)[i]; return true; }
EXPORT void begin(unsigned char* b,unsigned n,unsigned ports,const char* info,unsigned a,const char* setup,unsigned s) {
    tape.begin(b,n,ports);
    const char* t[]={info,setup}; const unsigned l[]={a,s};
    for(unsigned k=0;k<2;++k) { unsigned r; char* to=tape.text(r); for(unsigned i=0;i<l[k];++i) to[i]=t[k][i]; tape.keep((l[k]+3)&~3u); for(unsigned i=l[k];i&3;++i) to[i]=' '; }
}
EXPORT void frame(const void* pads,unsigned gone) { tape.frame(pads,gone); }
EXPORT void sum(unsigned f,unsigned v) { tape.sum(f,v); }
EXPORT unsigned frames() { return tape.frames; }
EXPORT unsigned used() { return tape.used(); }
EXPORT unsigned work(unsigned players) { return ReplayTape::WorkFor(players); }
EXPORT int write(const unsigned char* uid,const char* e,unsigned n,unsigned char* w,unsigned char* to,unsigned cap,unsigned stop) {
    out=to; at=0; room=cap; refuse=stop;
    return tape.write(*(const unsigned char (*)[16])uid,e,n,w,sink,nullptr)?int(at):-1;
}
EXPORT unsigned deflate(const unsigned char* in,unsigned n,unsigned char* to) { return replayDeflate(in,n,to); }
EXPORT unsigned crc(const void* d,unsigned n) { return replayCrc(0,d,n); }
''',["source/wii/replay_tape.cpp"])
rng=random.Random(5)
UID=bytes(range(16)); GON=bytearray(64); GON[0x39:0x3c]=b"GON"; GON=bytes(GON)
def tape(ports,frames,gone=(),sums=(),cap=400000,info={"v":1,"n":"Ä\"b"},setup={"v":1,"x":"y"*999}):
    """frames: bytes of 256 each (four pads). Returns (the parsed file or None, bytes kept in memory)."""
    buf=(c.c_uint*(cap//4))(); i=json.dumps(info,ensure_ascii=False).encode(); s=json.dumps(setup).encode()
    L.begin(buf,cap,ports,i,len(i),s,len(s))
    start=L.used()
    due=dict(sums)
    for n,f in enumerate(frames):
        L.frame(f,gone[n] if gone else 0)
        if n in due: L.sum(n,due[n]&0xffffffff)
    players=bin(ports).count("1"); need=L.work(players); guard=b"\xa5"*64
    work=c.create_string_buffer(b"\xa5"*(need+64),need+64); out=c.create_string_buffer(4<<20)
    e=json.dumps({"endMethod":"game","lastFrame":L.frames()-1}).encode()
    n=L.write(UID,e,len(e),work,out,len(out),1<<30)
    assert work.raw[need:]==guard,"wrote past the work memory"
    with tempfile.TemporaryDirectory() as d:
        p=Path(d)/"a.brep"; p.write_bytes(out.raw[:n]); r=replay.read(p)
    assert r.uid==UID and r.info==info and r.setup==setup and r.trailer and r.endg["endMethod"]=="game"
    assert not getattr(r,"truncated",None)
    assert L.write(UID,e,len(e),work,out,len(out),n//2)==-1      # a full card
    return r,L.used()-start,n
def same(r,ports,frames,gone=()):
    for n,s in enumerate(r.slots):
        for p in range(4):
            if ports>>p&1: assert s[p*64:p*64+64]==(GON if gone and gone[n]>>p&1 else frames[n][p*64:p*64+64]),(n,p)
def play(n,ports):
    pads=[bytearray(64) for _ in range(4)]; out=[]
    for _ in range(n):
        for p in range(4):
            if ports>>p&1 and rng.random()<.4:
                for _ in range(rng.randint(1,8)): pads[p][rng.randrange(64)]=rng.randrange(256)
        out.append(b"".join(bytes(x) for x in pads))
    return out
def test_deflate():
    cases=[b"",b"a",b"\0"*2,b"\0"*3,b"\0"*4,bytes(100000),bytes(range(256))*9,rng.randbytes(20000)]
    cases+=[b"x"+b"y"*n+b"z" for n in range(1,600)]
    cases+=[b"".join(bytes([rng.randrange(256)])*rng.choice((1,1,2,3,4,11,60,258,259,300)) for _ in range(200)) for _ in range(40)]
    for x in cases:
        o=c.create_string_buffer(len(x)*9//8+16+8); n=L.deflate(x,len(x),o)
        assert n<=len(x)*9//8+16 and zlib.decompress(o.raw[:n])==x
        assert L.crc(x,len(x))&0xffffffff==zlib.crc32(x)
def test_round_trip():
    for ports in (3,5,7,15,12):
        for n in (1,59,60,61,120,1000):
            f=play(n,ports); sums={k:rng.getrandbits(32) for k in range(7,n,8)}
            r,_,_=tape(ports,f,sums=sums)
            assert len(r.slots)==n and r.ports==ports; same(r,ports,f)
            assert r.checksums==[sums.get(k,0) for k in range(n)]
def test_sums_late_missing_and_wrong():
    f=play(200,3)
    # Two frames late, one missing, and others than every eighth: not kept.
    buf={15+2:0}; r,_,_=tape(3,f,sums={7:1,23:3,24:9,100:9,199:5})
    assert [(i,x) for i,x in enumerate(r.checksums) if x]==[(7,1),(23,3),(199,5)]
def test_gone():
    f=play(300,7); gone=[0]*150+[2]*150
    r,_,_=tape(7,f,gone); same(r,7,f,gone)
def test_worst_and_full():
    # Every byte of every pad new in every frame: it stops when the memory is full, and what it has is right.
    f=[rng.randbytes(256) for _ in range(2000)]
    r,used,_=tape(15,f,sums={k:k for k in range(7,2000,8)},cap=200000)
    assert 500<len(r.slots)<2000; same(r,15,f)
    assert r.checksums==[k if k%8==7 else 0 for k in range(len(r.slots))]
def test_idle_is_small():
    _,used,_=tape(3,[bytes(256)]*6000); assert used<=2*6000+4
def real(paths):
    for p in paths:
        r=replay.read(p)
        if not r.slots or r.first_frame: continue
        f=r.slots; sums={k:v for k,v in enumerate(r.checksums) if k%8==7}
        t,used,size=tape(r.ports,f,sums=sums,cap=1<<20,info=r.info,setup=r.setup)
        same(t,r.ports,f)
        print(f"{len(f):6} frames {used/len(f):5.2f} bytes a frame in memory, file {size/1024:6.0f} KB (the PC's {p.stat().st_size/1024:6.0f})  {p.name}")
if __name__=="__main__":
    a=[Path(x) for x in sys.argv[1:]]
    if a: real([q for p in a for q in (sorted(p.glob("*.brep"))[-12:] if p.is_dir() else [p])])
    else:
        for k,v in list(globals().items()):
            if k.startswith("test_"): v(); print(k,"ok")
