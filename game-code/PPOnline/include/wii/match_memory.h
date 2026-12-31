#pragma once
// The two match-start boundaries in GameplaySession.cpp and GameplayRollback.cpp.
// No allocation here. Never write a partial free list or a heap header.
namespace wii { namespace startMemory {
using U=unsigned;
constexpr U First=0x10000, Kept=0x7fff0000, Variables=0x935f0000, VariableBytes=4*0x880;
inline bool range(U a,U n) {
    return (a>=0x80004000u && a<0x81800000u && n<=0x81800000u-a) ||
           (a>=0x90000000u && a<0x93400000u && n<=0x93400000u-a);
}
inline bool block(U a,U lo,U end) {
    return a>lo && !(a&3) && a<end && end-a>=32;
}
template<class M> U prepareHeap(M& m,U lo,U size) {
    if(size<64 || (lo&3) || !range(lo,size)) return 0;
    const U end=lo+size,head=m.word(lo+0x20);
    if(!block(head,lo,end) || m.word(head+4)) return 0;
    U count=0;
    for(U a=head+32;a!=end;) {
        if(!block(a,lo,end) || m.word(a)!=lo) return 0;
        const U n=m.word(a+4);
        if(n<32 || (n&3) || n>end-a) return 0;
        ++count;
        a+=n;
    }
    // Only accept free links at real block boundaries. Detect cycles before filling.
    U a=head+32;
    for(U f=m.word(head+8);f && f!=head;f=m.word(f+8)) {
        if(!count-- || !block(f,lo,end)) return 0;
        if(a>f) a=head+32;
        while(a<f) a+=m.word(a+4);
        if(a!=f) return 0;
    }
    U bytes=0;
    for(U f=m.word(head+8);f && f!=head;f=m.word(f+8)) {
        const U n=m.word(f+4)-32;
        if(n) m.fill(f+32,0xcc,n);
        bytes+=n;
    }
    return bytes;
}
template<class M> bool gameHeap(M& m,U name) {
    if(!range(name,20)) return false;
    static const char* const names[]={"Fighter1Instance","Fighter2Instance","Fighter3Instance","Fighter4Instance",
        "FighterTechqniq","ItemInstance","StageInstance","Physics","InfoInstance"};
    for(const char* s:names) {
        U i=0;
        while(s[i] && m.byte(name+i)==(unsigned char)s[i]) ++i;
        if(!s[i] && !m.byte(name+i)) return true;
    }
    return false;
}
template<class M> U prepare(M& m) {
    U bytes=0;
    for(U i=1;i<0x48;++i) {
        const U e=0x80494958+16*i;
        if(gameHeap(m,m.word(e))) bytes+=prepareHeap(m,m.word(e+4),m.word(e+8));
    }
    // P+ Wii 3.2.1's Memory.asm keeps the four 0x880-byte records above
    // the ordinary heaps. Require its constructor hook before touching them.
    const U hook=0x80585540,op=m.word(hook);
    if((op&0xfc000003u)==0x48000000u) {
        const U target=hook+U(int(op<<6)>>6);
        if(range(target,64)) for(U i=0;i<16;++i) {
            if((m.word(target+4*i)&0xfc1fffffu)==(0x3c000000u|(Variables>>16))) {
                m.fill(Variables,0,VariableBytes);
                bytes+=VariableBytes;
                break;
            }
        }
    }
    return bytes;
}
// The 17 scheduler lists and the suspension list share the next link at +8.
template<class M,class Visit> bool tasks(M& m,Visit visit) {
    const U sched=m.word(0x805a0068);
    if((sched&3) || !range(sched,0x134)) return false;
    for(U i=0;i<18;++i) {
        U t=m.word(sched+(i==17?0x130:0x14+4*i));
        for(U n=0;n<4096 && !(t&3) && range(t,0x2c);++n) {
            if(visit(t,m.word(t+0x28))) return true;
            t=m.word(t+8);
        }
    }
    return false;
}
template<class M> void begin(M& m) {
    U next=Kept;
    tasks(m,[&](U t,U id) {
        if(id>=First && id<Kept) {
            while(next<0x80000000u && tasks(m,[&](U,U old){return old==next;})) ++next;
            if(next==0x80000000u) return true;
            m.put(t+0x28,next++);
        }
        return false;
    });
    m.put(0x8059c668,First);
}
template<class M> U counter(M& m,U wanted) {
    // Objects created during this match already have copies of their ids in attacks.
    // Keep those ids and continue above them, including on a guest's first match.
    tasks(m,[&](U,U id) {
        if(id>=wanted && id<Kept) wanted=id+1;
        return false;
    });
    return wanted;
}
} }
