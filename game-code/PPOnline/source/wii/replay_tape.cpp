#include "wii/replay_tape.h"
// include/wii/replay_tape.h
namespace wii {
using Byte=ReplayTape::Byte;
void ReplayTape::begin(Byte* buffer,unsigned bytes,unsigned who) {
    buf=buffer; cap=down=bytes&~3u; up=0;
    texts[0]=texts[1]=textN=frames=0;
    ports=who; players=0; full=false;
    for(unsigned p=0;p<4;++p) { players+=who>>p&1; for(unsigned& w:last[p]) w=0; }
}
char* ReplayTape::text(unsigned& room) { room=down-up; return (char*)buf+up; }
// A player whose pad is the frame before's: one zero. Else the number of changed words, and for each a byte (the word's
// index, a bit for each of its bytes that changed) and those bytes, XORed with the old ones.
void ReplayTape::frame(const void* pads,unsigned gone) {
    if(full) return;
    if(down-up<FrameMost+4) { full=true; return; }
    Byte* out=buf+up;
    for(unsigned p=0;p<4;++p) {
        if(!(ports>>p&1)) continue;
        static const unsigned nobody[Words]={};
        const unsigned* now=(const unsigned*)pads+p*Words;
        // PeerData::SetGoneMarker: nothing pressed, "GON" at 0x39.
        unsigned marked[Words];
        if(gone>>p&1) {
            for(unsigned i=0;i<Words;++i) marked[i]=nobody[i];
            Byte* m=(Byte*)marked+0x39; m[0]='G'; m[1]='O'; m[2]='N';
            now=marked;
        }
        unsigned* old=last[p];
        Byte* count=out++;
        unsigned n=0;
        for(unsigned i=0;i<Words;++i) {
            const unsigned x=now[i]^old[i];
            if(!x) continue;
            old[i]=now[i];
            ++n;
            Byte* head=out++;
            const Byte* b=(const Byte*)&x;
            unsigned bits=0;
            for(unsigned k=0;k<4;++k) if(b[k]) { bits|=1u<<k; *out++=b[k]; }
            *head=Byte(i<<4|bits);
        }
        *count=Byte(n);
    }
    up=unsigned(out-buf);
    ++frames;
}
// The k-th from the end is the one after frame k*Every+Every-1; one that never came stays 0, as on the PC.
void ReplayTape::sum(unsigned after,unsigned value) {
    if(after%Every!=Every-1 || full) return;
    const unsigned k=after/Every,had=(cap-down)/4;
    if(k<had) { ((unsigned*)(buf+cap))[-1-int(k)]=value; return; }
    if(k-had>64 || down-up<4*(k-had+1)+FrameMost) return;
    for(unsigned i=had;i<k;++i) { down-=4; *(unsigned*)(buf+down)=0; }
    down-=4; *(unsigned*)(buf+down)=value;
}

// ---- the file
unsigned replayCrc(unsigned crc,const void* data,unsigned n) {
    static const unsigned table[16]={0,0x1db71064,0x3b6e20c8,0x26d930ac,0x76dc4190,0x6b6b51f4,0x4db26158,0x5005713c,   // of half a byte
        0xedb88320,0xf00f9344,0xd6d6a3e8,0xcb61b38c,0x9b64c2b0,0x86d3d2d4,0xa00ae278,0xbdbdf21c};
    const Byte* p=(const Byte*)data;
    crc=~crc;
    while(n--) { crc^=*p++; crc=crc>>4^table[crc&15]; crc=crc>>4^table[crc&15]; }
    return ~crc;
}
// Named functions, not lambdas: the console's compiler gives two lambdas of one function that take the same types one name,
// and calls the first for both.
namespace {
struct Bits {
    Byte* at; unsigned hold,held;
    void put(unsigned bits,unsigned count) {
        hold|=bits<<held; held+=count;
        while(held>=8) { *at++=Byte(hold); hold>>=8; held-=8; }
    }
    void code(unsigned c,unsigned count) {                        // Huffman codes go in from their top bit
        unsigned r=0;
        for(unsigned i=0;i<count;++i) r|=(c>>i&1)<<(count-1-i);
        put(r,count);
    }
    void symbol(unsigned s) {
        if(s<144) code(0x30+s,8); else if(s<256) code(0x190+s-144,9); else if(s<280) code(s-256,7); else code(0xc0+s-280,8);
    }
    void repeat(unsigned length) {                                // 3 to 258 of the byte before
        if(length==258) symbol(285);
        else {
            const unsigned l=length-3;
            unsigned extra=0;
            while(l>>(extra+3)) ++extra;                          // RFC 1951, 3.2.5: four lengths to each number of extra bits
            symbol(257+4*extra+(l>>extra));
            put(l&((1u<<extra)-1),extra);
        }
        code(0,5);                                                // distance 1
    }
};
}
// One block of the fixed code. Repeats of the byte before are the only matches looked for: a pad that did not change is
// 64 zeros, and there is little else to find.
unsigned replayDeflate(const Byte* in,unsigned n,Byte* out) {
    Bits o={out,0,0};
    *o.at++=0x78; *o.at++=0x01;
    o.put(1,1); o.put(1,2);
    unsigned a=1,b=0,left=0;
    for(unsigned i=0;i<n;) {
        unsigned run=0;
        if(i) while(run<258 && i+run<n && in[i+run]==in[i-1]) ++run;
        if(run<3) { run=1; o.symbol(in[i]); } else o.repeat(run);
        while(run--) { a+=in[i++]; b+=a; if(++left==5000) { a%=65521; b%=65521; left=0; } }
    }
    a%=65521; b%=65521;
    o.symbol(256);
    if(o.held) o.put(0,8-o.held);
    const unsigned adler=b<<16|a;
    for(int s=24;s>=0;s-=8) *o.at++=Byte(adler>>s);
    return unsigned(o.at-out);
}
namespace {
void le(Byte* to,unsigned v) { for(unsigned i=0;i<4;++i) to[i]=Byte(v>>8*i); }
struct File {
    ReplayTape::Sink sink; void* to; unsigned at; bool ok;
    void put(const void* data,unsigned n) { if(ok && n) ok=sink(to,data,n); at+=n; }
    void chunk(const char* type,unsigned flags,const void* stored,unsigned n,unsigned raw) {
        Byte head[20];
        for(unsigned i=0;i<4;++i) head[i]=Byte(type[i]);
        le(head+4,flags); le(head+8,n); le(head+12,raw); le(head+16,replayCrc(0,stored,n));
        put(head,sizeof head);
        put(stored,n);
    }
};
}
bool ReplayTape::write(const Byte (&uid)[16],const char* endg,unsigned endgN,Byte* work,Sink sink,void* to) const {
    enum : unsigned { Deflated=1,Critical=2 };
    File f={sink,to,0,true};
    Byte head[32]={0x89,'B','R','P',13,10,0x1a,10,1,0,0,0,32,0,0,0};
    for(unsigned i=0;i<16;++i) head[16+i]=uid[i];
    f.put(head,sizeof head);
    f.chunk("INFO",0,buf,texts[0],texts[0]);
    f.chunk("SETP",Critical,buf+texts[0],texts[1],texts[1]);
    Byte* const raw=work;
    Byte* const packed=work+((RawFor(players)+15)&~15u);
    const Byte* in=buf+texts[0]+texts[1];
    const unsigned sums=(cap-down)/4;
    Byte ended[4][Pad];
    for(unsigned first=0;first<frames && f.ok;first+=Chunk) {
        const unsigned count=frames-first<Chunk?frames-first:unsigned(Chunk),n=8+count*(Pad*players+4)+2;
        for(unsigned i=0;i<n;++i) raw[i]=0;
        le(raw,first); raw[4]=Byte(count); raw[6]=Byte(ports);
        // A chunk stands alone: its first frame is the whole pad, so the state before it comes from the chunk before.
        for(unsigned i=0;i<count;++i) {
            unsigned k=0;
            for(unsigned p=0;p<4;++p) {
                if(!(ports>>p&1)) continue;
                Byte* pad=raw+8+Pad*(count*k+i);
                ++k;
                for(unsigned words=*in++;words--;) {
                    const Byte h=*in++;
                    for(unsigned b=0;b<4;++b) if(h>>b&1) pad[(h>>4)*4+b]=*in++;
                }
            }
        }
        // So far every frame is the change from the one before it, the chunk's first too: made whole with what the last
        // chunk ended on.
        for(unsigned k=0;k<players;++k) {
            Byte* pad=raw+8+Pad*count*k;
            if(!first) for(unsigned j=0;j<Pad;++j) ended[k][j]=0;
            for(unsigned j=0;j<Pad;++j) {
                Byte v=pad[j]^=ended[k][j];
                for(unsigned i=1;i<count;++i) v^=pad[Pad*i+j];
                ended[k][j]=v;
            }
        }
        for(unsigned i=0;i<count;++i) {
            const unsigned after=first+i,s=after/Every;
            if(after%Every==Every-1 && s<sums) le(raw+8+count*Pad*players+4*i,((const unsigned*)(buf+cap))[-1-int(s)]);
        }
        f.chunk("FRMS",Deflated|Critical,packed,replayDeflate(raw,n,packed),n);
    }
    const unsigned end=f.at;
    f.chunk("ENDG",0,endg,endgN,endgN);
    Byte tail[16]={'B','R','P','T'};
    le(tail+4,end); le(tail+8,frames-1); le(tail+12,replayCrc(0,tail,12));
    f.put(tail,sizeof tail);
    return f.ok;
}
}
