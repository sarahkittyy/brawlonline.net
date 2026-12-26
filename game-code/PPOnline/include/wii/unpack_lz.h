#pragma once
namespace wii {
// The packed file in pieces, for a match of 3 or 4 fighters in which no heap has room for it in one: the pieces go where there is room
// and lz() reads across them. `left` bounds every read, the caller's size every write: a broken file leaves the rest zero.
struct Pieces {
    enum { Most=12 };
    struct { const unsigned char* at; unsigned n; } part[Most];
    unsigned count,now; const unsigned char *p,*end;
    bool broken;
    unsigned get() {
        while(p==end) { if(++now>=count) { broken=true; now=count; return 0; } p=part[now].at; end=p+part[now].n; }
        return *p++;
    }
};
// CXUncompressLZ (0x80206018): LZ10, and LZ11 when the first byte's low half is set.
inline bool lz(Pieces& s,unsigned char* out,unsigned size) {
    s.now=0; s.broken=false; s.p=s.part[0].at; s.end=s.p+s.part[0].n;
    const bool wide=s.get()&15;
    unsigned n=s.get(); n|=s.get()<<8; n|=s.get()<<16;
    if(!n) { n=s.get(); n|=s.get()<<8; n|=s.get()<<16; n|=s.get()<<24; }
    if(n>size) return false;
    unsigned at=0;
    while(at<n) {
        unsigned flags=s.get();
        for(unsigned i=0;i<8 && at<n;++i,flags<<=1) {
            if(!(flags&0x80)) { out[at++]=(unsigned char)s.get(); if(s.broken) return false; continue; }
            unsigned a=s.get(),length=(a>>4)+(wide?1:3);
            if(wide && a>>4==0) { const unsigned b=s.get(); length=((a&15)<<4|b>>4)+0x11; a=b; }
            else if(wide && a>>4==1) { const unsigned b=s.get(),c=s.get(); length=((a&15)<<12|b<<4|c>>4)+0x111; a=c; }
            const unsigned back=((a&15)<<8|s.get())+1;
            if(s.broken || back>at) return false;
            if(length>n-at) length=n-at;
            for(;length;--length,++at) out[at]=out[at-back];
        }
    }
    return true;
}
}
