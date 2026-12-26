"""The costume files' unpacking from several pieces (include/wii/unpack_lz.h): real Project+ costumes from the test card, LZ10 and LZ11 made
here, cut at any place, against a plain decoder; then broken files: never a write past the output, never a byte from outside the pieces."""
import ctypes as c,random,sys
from pathlib import Path
sys.path.insert(0,str(Path(__file__).parent/"host")); from build import dll
sys.path[:0]=["C:/BrawlLab/native/run/deps","C:/BrawlLab/native/tools/sdcard"]
L=dll("unpack_lz",r"""
#include "wii/unpack_lz.h"
static wii::Pieces s;
EXPORT int unpack(const unsigned char* const* at,const unsigned* n,unsigned count,unsigned char* out,unsigned size) { s.count=count; for(unsigned i=0;i<count;++i) { s.part[i].at=at[i]; s.part[i].n=n[i]; } return wii::lz(s,out,size); }
""",[])
def plain(d):
    wide=d[0]&15; n=int.from_bytes(d[1:4],"little"); p=4
    if not n: n=int.from_bytes(d[4:8],"little"); p=8
    o=bytearray()
    while len(o)<n:
        f=d[p]; p+=1
        for _ in range(8):
            if len(o)>=n: break
            if f&0x80:
                a=d[p]
                if not wide: k=(a>>4)+3
                elif a>>4==0: k=((a&15)<<4|d[p+1]>>4)+0x11; p+=1; a=d[p]
                elif a>>4==1: k=((a&15)<<12|d[p+1]<<4|d[p+2]>>4)+0x111; p+=2; a=d[p]
                else: k=(a>>4)+1
                b=((a&15)<<8|d[p+1])+1; p+=2; k=min(k,n-len(o))
                if b>=k: o+=o[len(o)-b:len(o)-b+k]
                else:
                    for _ in range(k): o.append(o[-b])
            else: o.append(d[p]); p+=1
            f=f<<1&0xff
    return bytes(o)
def pack(raw,wide,rng):
    out=bytearray([0x11 if wide else 0x10])+len(raw).to_bytes(3,"little"); i=0; last={}
    while i<len(raw):
        f=0; part=bytearray()
        for bit in range(8):
            if i>=len(raw): break
            j=last.get(raw[i:i+3],-1); k=0
            if j>=0 and i-j<=4096 and rng.random()<.95:
                while k<(70000 if wide else 18) and i+k<len(raw) and raw[j+k]==raw[i+k]: k+=1
            if k>=3:
                f|=0x80>>bit; b=i-j-1
                if not wide: part+=bytes([(k-3)<<4|b>>8,b&255])
                elif k<=0x10: part+=bytes([(k-1)<<4|b>>8,b&255])
                elif k<=0x110: part+=bytes([(k-0x11)>>4,((k-0x11)&15)<<4|b>>8,b&255])
                else: q=k-0x111; part+=bytes([0x10|q>>12,q>>4&255,(q&15)<<4|b>>8,b&255])
            else: part.append(raw[i]); k=1
            for x in range(i,i+min(k,64)): last[raw[x:x+3]]=x
            i+=k
        out.append(f); out+=part
    return bytes(out)
def ours(d,cuts,size):
    e=[0,*sorted(cuts),len(d)]; parts=[d[a:b] for a,b in zip(e,e[1:])]; bufs=[c.create_string_buffer(b"\xEE"*16+x+b"\xEE"*16) for x in parts]
    at=(c.c_void_p*len(parts))(*[c.addressof(b)+16 for b in bufs]); n=(c.c_uint*len(parts))(*map(len,parts)); out=c.create_string_buffer(b"\xC3"*(size+64),size+64)
    r=L.unpack(at,n,len(parts),c.byref(out,32),size); raw=out.raw; assert raw[:32]==b"\xC3"*32 and raw[-32:]==b"\xC3"*32,"wrote outside"; return r,raw[32:-32]
rng=random.Random(4); n=0
for wide in (0,1):
    for _ in range(300):
        raw=b"".join(rng.choice([bytes([rng.randrange(256)])*rng.randint(1,700),rng.randbytes(rng.randint(1,60)),b"costume"*rng.randint(1,30)]) for _ in range(rng.randint(1,40))); d=pack(raw,wide,rng); assert plain(d)==raw
        r,o=ours(d,[rng.randint(0,len(d)) for _ in range(rng.randint(0,11))],len(raw)); assert r and o==raw; n+=1
print("PASS",n,"files packed here, both formats, cut into up to 12 pieces at any byte")
import fat32; done=0
with open("C:/BrawlLab/check_sd.raw","rb") as f:
    card=fat32.Fat32(f)
    for name in ("sheik/FitSheik00","zelda/FitZelda00","samus/FitSamus27","samus/FitSamus09","fox/FitFox00","link/FitLink00"):
        try: d=bytes(card.read_file(f"/Project+/pf/fighter/{name}.pac"))
        except Exception as e: print("   not on the card:",name,type(e).__name__); continue
        if d[0]&0xf0!=0x10: print("   not packed:",name,hex(d[0]),len(d)); continue
        raw=plain(d)
        for cuts in ([],[700000],[500000,700000],[100000*i for i in range(1,10)],[rng.randrange(len(d)) for _ in range(11)]):
            r,o=ours(d,[x for x in cuts if x<len(d)],len(raw)); assert r and o==raw,name
        done+=1; print("PASS",name,len(d),"to",len(raw),"bytes, five ways to cut it")
assert done>=3,"too few real costumes were tested"
raw=b"abcabcabcabd"*200; d=pack(raw,1,rng); bad=0
for _ in range(60000):
    x=bytearray(d)
    for _ in range(rng.randint(1,4)): x[rng.randrange(len(x))]=rng.randrange(256)
    x=bytes(x[:rng.randint(4,len(x))]) if rng.random()<.4 else bytes(x); r,_o=ours(x,[rng.randint(0,len(x)) for _ in range(3)],len(raw)); bad+=not r
print("PASS 60000 broken files,",bad,"refused, nothing written outside the output")
