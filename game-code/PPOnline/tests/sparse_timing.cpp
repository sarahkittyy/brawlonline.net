// Standalone Dolphin-only timing probe. The optional data comes from a paused offline match.
#include "wii/sparse_undo.h"
#include "wii/sparse_layout.h"
using U=unsigned;
extern "C" void* memset(void* dst,int c,unsigned size) {
    auto p=(volatile unsigned char*)dst;
    for(U i=0;i<size;++i) p[i]=c;
    return dst;
}
static U now() {
    U stamp;
    asm volatile("mftb %0":"=r"(stamp)::"memory");
    return stamp;
}
extern "C" void run() {
    auto out=(volatile U*)0x80080000;
    auto data=(U*)0x80200000;
    auto pool=(U*)0x80100000;
    wii::SparseUndo u{};
    constexpr U budget=736*1024;
#ifdef FROM_MATCH
    out[0]=11;
    while(out[13]!=1) {}
    U words=out[14];
    if(!words || words>wii::SparseLayout::MaxPages*256 || words%256) return;
#else
    constexpr U depth=7;
    constexpr U words=1315840/4;
    out[0]=1;
    U v=123;
    for(U j=0;j<words;++j) data[j]=(v=v*1664525+1013904223);
#endif
    U left=(budget-sizeof(u))/4;
#ifdef FROM_MATCH
    wii::SparseLayout layout;
    wii::SparseLayout::Span spans[wii::SparseLayout::MaxSpans];
    left-=(sizeof(layout)+sizeof(spans))/4;
#ifdef WII_SPARSE_AUDIT
    // MatchCapture also holds nine heap descriptors, seven counters and a tail page.
    left-=9*2+7+256;
#endif
    U depth=out[114];
    if(depth<1 || depth>7) return;
    U count=out[15];
    if(!count || count>wii::SparseLayout::MaxSpans) return;
    U offset=0;
    for(U i=0;i<count;++i) {
        U n=out[16+i];
        if(!n || n>words || offset+n>wii::SparseLayout::MaxPages*256+wii::SparseLayout::MaxSpans*64) return;
        spans[i]={data+offset,n};
        offset+=n+64;
    }
    if(!layout.build(spans,count,words,pool,left)) return;
    u.mapped=layout.pages;
    out[112]=layout.edgeCount;
    out[113]=budget-sizeof(u)-4*left;
#endif
    U t=now();
#ifdef FROM_MATCH
    layout.transfer(false);
#endif
    if(!u.warm(data,words,pool,left)) return;
    out[1]=now()-t;
#ifdef FROM_MATCH
    out[0]=12;
    while(out[13]!=2) {}
#else
    for(U p=0;p<135;++p) data[p*256]^=1;
#endif
    t=now();
#ifdef FROM_MATCH
    layout.transfer(false);
#endif
    if(!u.start(data)) return;
    out[2]=now()-t;
    U initial=u.current;
    out[0]=2;
    for(U round=0;round<depth;++round) {
#ifdef FROM_MATCH
        out[0]=13+round;
        while(out[13]!=3+round) {}
#else
        for(U p=0;p<135;++p) for(U j=0;j<128;++j) {
            U pattern=(j+round+(p%65)*131)*0x91311243u;
            data[p*256+j]^=pattern;
        }
        constexpr U stride=(words/256-301)/17;
        static_assert(stride && (300+17*stride)*256+depth<=words,
                      "synthetic cold changes must stay inside the test image");
        for(U p=0;p<18;++p) data[(300+p*stride)*256+round]^=round+1;
#endif
        t=now();
#ifdef FROM_MATCH
        layout.transfer(false);
#endif
#ifdef BO_PENDING
        if(round+1==depth) break;
#endif
        if(!u.capture(data)) return;
        out[3+round]=now()-t;
        out[0]=3+round;
    }
    out[11]=budget-u.capacity+u.used;
#ifdef BO_PENDING
    // Include the final gather and direct undo in restore time.
    if(!u.restorePending(data,0) || u.current!=initial) return;
#else
    t=now();
    if(!u.restore(data,0) || u.current!=initial) return;
#endif
#ifdef FROM_MATCH
    layout.transfer(true);
#endif
    out[10]=now()-t;
    out[12]=*(volatile U*)0x800000f8;
    out[0]=10;
}
extern "C" __attribute__((naked)) void _start() {
    asm volatile("lis 1,0x8007\n\tbl run\n\t1: b 1b\n\t"
                 // ELF platform marker for Dolphin's Wii loader. Never executed.
                 ".long 0x7c13fba6\n\t");
}
