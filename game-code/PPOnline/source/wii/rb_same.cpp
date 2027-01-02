// rb_same.h. In the rollback module: the plugin has no room for it.
#ifdef WII_ROLLBACK_MODULE
#include "wii/rb.h"
#include "wii/rb_same.h"
namespace wii { namespace rb {
namespace {
using U=unsigned; using Byte=unsigned char;
#ifdef WII_HOST_TEST
double rootEstimate(double v);
#else
inline double rootEstimate(double v) { double r; asm("frsqrte %0,%1":"=f"(r):"f"(v)); return r; }
#endif
// What the game makes of the main stick: capped to a circle of 100 and cut to whole numbers, by the same estimate of
// the root; nothing up to 27, all the way from 97 on.
int axis(int v) { return v>-28 && v<28?0:v>96?97:v<-96?-97:v; }
int mainStick(const Byte* p) {
    int x=(signed char)p[0x30],y=(signed char)p[0x31];
    const int r=x*x+y*y;
    if(r>10000) { const double scale=100*rootEstimate(r); x=int(x*scale); y=int(y*scale); }
    return axis(x)*256+axis(y);
}
// Inside all of the C-stick's lines (no attack, no second jump, and from 26 upwards a C-stick jump is a full hop): -1, 0
// or 1, the side of its height, which the game keeps. Else 2.
int cstickAtRest(const Byte* p) {
    const int x=(signed char)p[0x32],y=(signed char)p[0x33];
    if(x*x+y*y>=2500 || x>42 || x<-42 || y>25 || y<-42) return 2;
    return (y>0)-(y<0);
}
}
bool PadReader::same(const Byte* a,const Byte* b,U port) const {
    bool differs=false;
    for(U i=0;i<64;++i) if(a[i]!=b[i]) {
        if(i-0x30>=6) return false;           // a button, the controller's kind, an error
        differs=true;
    }
    if(!differs) return true;
    if(a[0x38] || a[0x3c] || a[0x3d] || a[0x3e] || a[0x3f]) return false; // an error, or not a GameCube controller
    if((a[0x30]!=b[0x30] || a[0x31]!=b[0x31]) && (!stick || mainStick(a)!=mainStick(b))) return false;
    if((a[0x32]!=b[0x32] || a[0x33]!=b[0x33]) && (!cstick || cstickAtRest(a)==2 || cstickAtRest(a)!=cstickAtRest(b))) return false;
    for(U t=0;t<2;++t) {
        const Byte x=a[0x34+t],y=b[0x34+t];
        if(x!=y && (!triggers || (actions[12*port+t]==3 && (x<45)!=(y<45)))) return false; // 3: Shield, by how far it is in
    }
    return true;
}
#ifndef WII_HOST_TEST
namespace {
PadReader reader;
U word(U a) { return *(const volatile U*)a; }
// `branches`: words left out, where the code handler put a branch to wherever its code is on this card.
U crc(U from,U size,const U* branches=nullptr,U n=0) {
    U c=~0u;
    for(U i=0;i<size;++i) {
        Byte b=*(const Byte*)(from+i);
        for(U k=0;k<n;++k) if(from+i-branches[k]<4) b=0;
        c^=b; for(U k=0;k<8;++k) c=(c>>1)^(c&1?0xedb88320u:0);
    }
    return ~c;
}
U branch(U pc) { const U op=word(pc); return (op&0xfc000003)!=0x48000000?0:pc+(((op&0x03fffffc)^0x02000000)-0x02000000); }
struct Hook { U pc,words,sum; };
bool hooked(const Hook* h,U n) {
    for(;n--;++h) {
        const U s=branch(h->pc),z=(h->words-1)*4;
        if(s<0x80500000 || s>=0x805a0000 || branch(s+z)!=h->pc+4 || crc(s,z)!=h->sum) return false;
    }
    return true;
}
}
// Never by the folder's name: code that differs only makes what it reads count in full.
void readPadCode() {
    reader.stick=reader.cstick=reader.triggers=false;
    reader.actions=(const Byte*)0x805b7480;
    static const U values[][2]={{0x805a1790,0x43300000},{0x805a1794,0x80000000},{0x805a17f8,0},{0x805a1800,0x3f800000},
        {0x805a1804,0xbf800000},{0x805a1808,0x3e8f5c29},{0x805a3778,0x3f800000},{0x805a2cec,0x42c80000}};
    for(const auto& v:values) if(word(v[0])!=v[1]) return;
    static const Hook main[]={{0x8004819c,38,0x724b09f4}},
        shoulder[]={{0x80029700,12,0xbe87ccab},{0x80029708,12,0x3b645f70},{0x80913190,226,0x48d376d5}},
        c[]={{0x800489f8,32,0x382455dc},{0x80048b74,4,0xe417e80f},{0x80048bb0,50,0xf63c5c0b},{0x80048bc4,6,0x8cbd4b85},
            {0x80048bdc,4,0xacc0232f},{0x80876f18,8,0x7ca9a44f},{0x80876628,12,0x0b31cbe1}};
    static const U mainAt[]={0x8004819c},cAt[]={0x800489f8,0x80048b74,0x80048bb0,0x80048bc4,0x80048bdc};
    reader.stick=word(0x805a17fc)==0x3c292a30 && hooked(main,1) && crc(0x8004819c,180,mainAt,1)==0x204e429a;
    reader.triggers=hooked(shoulder,3);
    if(!reader.triggers || word(0x80b88350)!=0x3f333333 || word(0x80b8835c)!=0x3f28f5c3 ||
       crc(0x800489a0,592,cAt,5)!=0xff45771d || !hooked(c,7)) return;
    const U code=branch(0x80876f18),hi=word(code+4),lo=word(code+8);  // the helper of automatic smash DI, by lis and ori
    reader.cstick=hi>>16==0x3c00 && lo>>16==0x6000 && crc(hi<<16|(lo&0xffff),144)==0x971e188b;
}
bool samePads(const Byte* played,const Byte* real,U port) {
    if(!reader.same(played,real,port)) return false;
    for(U i=0x30;i<0x36;++i) if(played[i]!=real[i]) { ++stats.spared; break; }
    return true;
}
#endif
} }
#endif
