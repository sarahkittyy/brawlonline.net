// The game's echo and reverb, in a third of the time. The sound interrupt runs both five or six times a frame, new or
// played again: AX's reverb (fn_80202A58) goes through all of its delay lines one sample at a time and reads every
// position again for each. With the delay (fn_80203A10) that was about 1 ms of every frame. The same arithmetic here
// line by line, two samples per instruction where they do not depend on each other. Same sound to the bit (but for
// an echo that has died out, below), left in the same places: the game's own code can go on at any call, and does for a setting the game never uses (0 returned).
#ifdef WII_ROLLBACK_MODULE
#include "wii/rb_replay.h"
#include "wii/rb_game.h"
namespace wii { namespace rb {
using U=unsigned;
namespace {
enum : U { Count=96, ReverbAt=0x80202a58u, ReverbWas=0x9421ff90u, DelayAt=0x80203a10u, DelayWas=0x9421ffe0u,
           ReverbStub=0x80000a60u, DelayStub=0x80000a70u }; // behind rb_quiet.cpp's `linked`
// The paired instructions, which this assembler does not know.
#define W2(x) #x
#define W(x) W2(.long x) "\n\t"
#define PLOAD(d,at,a,one)  W(0xe0000000+(d<<21)+(a<<16)+(one<<15)+at)
#define PSTORE(d,at,a,one) W(0xf0000000+(d<<21)+(a<<16)+(one<<15)+at)
#define PADD(d,a,b) W(0x1000002a+(d<<21)+(a<<16)+(b<<11))
#define PSUB(d,a,b) W(0x10000028+(d<<21)+(a<<16)+(b<<11))
#define PMUL(d,a,c) W(0x10000032+(d<<21)+(a<<16)+(c<<6))
#define BOTH(d)     W(0x10000420+(d<<21)+(d<<16)+(d<<11))  // the first half in both
#define SECOND(d,a) W(0x100004e0+(d<<21)+(a<<16)+(a<<11))  // the second half in both
// Only f0 to f13, in the C++ below too (no float kept over a call): the interrupt keeps no more of a pair than its
// first half. r2 is the game's own, with its constants.
#define NAKED extern "C" __attribute__((naked,noinline,used)) void
// x: the samples as floats. `at` holds two doubles.
NAKED boRvFloats(const int* in,float* x,U pairs,U* at) { asm(
    "mtctr 5\n\tlis 7,0x4330\n\tlis 8,0x8000\n\tstw 7,0(6)\n\tstw 7,8(6)\n\tstw 8,4(6)\n\tlfd 1,0(6)\n\t"
    "1: lwz 7,0(3)\n\tlwz 8,4(3)\n\txoris 7,7,0x8000\n\txoris 8,8,0x8000\n\tstw 7,4(6)\n\tstw 8,12(6)\n\taddi 3,3,8\n\t"
    "lfd 2,0(6)\n\tlfd 3,8(6)\n\tfsubs 2,2,1\n\tfsubs 3,3,1\n\tstfs 2,0(4)\n\tstfs 3,4(4)\n\taddi 4,4,8\n\tbdnz 1b\n\tblr"); }
// x becomes the sum of three lines, each of which gets x and its own echo.
#define COMBS(at,one) PLOAD(0,at,4,one) PLOAD(4,at,5,one) PMUL(6,0,1) PLOAD(5,at,6,one) PMUL(7,4,2) PLOAD(8,at,3,one) \
    PADD(9,0,4) PMUL(10,5,3) PADD(6,8,6) PADD(7,8,7) PADD(9,9,5) PADD(10,8,10) \
    PSTORE(6,at,4,one) PSTORE(7,at,5,one) PSTORE(10,at,6,one) PSTORE(9,at,3,one)
NAKED boRvCombs(float* x,float* a,float* b,float* c,U n,float ga,float gb,float gc) { asm(
    BOTH(1) BOTH(2) BOTH(3) "srwi. 8,7,2\n\trlwinm 7,7,0,30,31\n\tli 9,64\n\tbeq 2f\n\tmtctr 8\n\t"
    "1: dcbt 9,4\n\tdcbt 9,5\n\tdcbt 9,6\n\t" COMBS(0,0) COMBS(8,0)
    "addi 3,3,16\n\taddi 4,4,16\n\taddi 5,5,16\n\taddi 6,6,16\n\tbdnz 1b\n\t"
    "2: cmpwi 7,0\n\tbeqlr\n\tmtctr 7\n\t"
    "3: " COMBS(0,1) "addi 3,3,4\n\taddi 4,4,4\n\taddi 5,5,4\n\taddi 6,6,4\n\tbdnz 3b\n\tblr"); }
NAKED boRvPass(float* x,float* line,U n,float k) { asm(
    BOTH(1) "srwi. 8,5,2\n\trlwinm 5,5,0,30,31\n\tli 9,64\n\tbeq 2f\n\tmtctr 8\n\t"
    "1: dcbt 9,4\n\t" PLOAD(2,0,4,0) PLOAD(3,8,4,0) PLOAD(4,0,3,0) PMUL(6,2,1) PLOAD(5,8,3,0) PMUL(7,3,1) PADD(4,4,6) PADD(5,5,7)
    PSTORE(4,0,4,0) PMUL(6,4,1) PSTORE(5,8,4,0) PMUL(7,5,1) PSUB(2,2,6) "addi 4,4,16\n\t" PSUB(3,3,7) PSTORE(2,0,3,0) PSTORE(3,8,3,0)
    "addi 3,3,16\n\tbdnz 1b\n\t"
    "2: cmpwi 5,0\n\tbeqlr\n\tmtctr 5\n\t"
    "3: lfs 2,0(4)\n\tlfs 4,0(3)\n\tfmuls 6,2,1\n\tfadds 4,4,6\n\tstfs 4,0(4)\n\tfmuls 6,4,1\n\tfsubs 2,2,6\n\tstfs 2,0(3)\n\t"
    "addi 3,3,4\n\taddi 4,4,4\n\tbdnz 3b\n\tblr"); }
NAKED boRvLow(float* x,float* state,U n,float before) { asm(
    "mtctr 5\n\tlfs 0,-0x5a00(2)\n\tfmr 2,1\n\tfsubs 1,0,1\n\tlfs 3,0(4)\n\t"
    "1: lfs 4,0(3)\n\tfmuls 5,2,3\n\tfmuls 4,1,4\n\tfadds 3,4,5\n\tstfs 3,0(3)\n\taddi 3,3,4\n\tbdnz 1b\n\tstfs 3,0(4)\n\tblr"); }
// Every channel with some of the two others.
#define OUT(f,a) "fctiwz 10," #f "\n\t" SECOND(f,f) "fctiwz 11," #f "\n\tstfiwx 10,0," #a "\n\tstfiwx 11,9," #a "\n\taddi " #a "," #a ",8\n\t"
NAKED boRvMix(const float* l,const float* r,const float* s,int* ol,int* outr,int* os,U pairs,float wet,float cross,float gain) { asm(
    BOTH(1) BOTH(2) BOTH(3) "mtctr 9\n\tli 9,4\n\t"
    "1: " PLOAD(4,0,3,0) PLOAD(5,0,4,0) PLOAD(6,0,5,0) PMUL(4,4,1) PMUL(5,5,1) PMUL(6,6,1) "addi 3,3,8\n\taddi 4,4,8\n\taddi 5,5,8\n\t"
    PADD(7,5,6) PADD(8,4,6) PADD(9,4,5) PMUL(7,7,2) PMUL(8,8,2) PMUL(9,9,2) PADD(7,4,7) PADD(8,5,8) PADD(9,6,9)
    PMUL(7,7,3) PMUL(8,8,3) PMUL(9,9,3) OUT(7,6) OUT(8,7) OUT(9,8) "bdnz 1b\n\tblr"); }
// The echo: each sample of the line comes out at `loud`/128 and stays at `keep`/128 with the new one on top. n is not 0.
#define ECHO1 "lwz 8,0(3)\n\tlwz 10,0(4)\n\tmullw 12,8,6\n\tmullw 8,8,7\n\tsrawi 12,12,7\n\tadd 10,10,12\n\t" \
    "srawi 8,8,7\n\tstw 10,0(3)\n\tstw 8,0(4)\n\taddi 3,3,4\n\taddi 4,4,4\n\t"
#define ECHO2(p,q) "lwz 8," #p "(3)\n\tlwz 9," #q "(3)\n\tlwz 10," #p "(4)\n\tmullw 12,8,6\n\tlwz 11," #q "(4)\n\t" \
    "mullw 8,8,7\n\tsrawi 12,12,7\n\tmullw 0,9,6\n\tadd 10,10,12\n\tsrawi 8,8,7\n\tmullw 9,9,7\n\tstw 10," #p "(3)\n\t" \
    "srawi 0,0,7\n\tstw 8," #p "(4)\n\tadd 11,11,0\n\tsrawi 9,9,7\n\tstw 11," #q "(3)\n\tstw 9," #q "(4)\n\t"
extern "C" __attribute__((naked,noinline,used)) void boRvEcho(U* line,U* x,U n,U keep,U loud) { asm(
    "andi. 0,5,7\n\tbeq 2f\n\tmtctr 0\n\t1: " ECHO1 "bdnz 1b\n\t"
    "2: srwi. 0,5,3\n\tbeq 4f\n\tmtctr 0\n\t"
    "3: li 0,64\n\tdcbt 3,0\n\t" ECHO2(0,4) ECHO2(8,12) ECHO2(16,20) ECHO2(24,28) "addi 3,3,32\n\taddi 4,4,32\n\tbdnz 3b\n\t"
    "4: blr"); }

float mixed[3][Count];
bool used;                              // mixed[2] is not all zero
// A channel nobody uses (the third one: the console plays in stereo) is left alone once every sample of its lines
// has been read as zero, one time around the longest of them, until something comes in.
// The echo's channels too, and there "nothing" is a sample of 0 or -1: -1 * 38 >> 7 is -1 again, so an echo that was
// used once goes round with those for good, and never louder. Left out, the sound is at most 1 of 32,768 off. (Of the two
// echoes one is idle like that on the stage measured, with a line of 51 KB to read and write again and again.)
struct Quiet { U effect,samples[3]; } quiet[4];
Quiet& of(U effect) {
    for(auto& q:quiet) if(q.effect==effect) return q;
    for(auto& q:quiet) if(!q.effect) { q.effect=effect; return q; }
    quiet[0]={effect,{0,0,0}}; return quiet[0];
}
inline U& at(U a) { return *(U*)a; }
inline float& real(U a) { return *(float*)a; }
inline U least(U a,U b) { return a<b?a:b; }
inline U after(U i,U n) { for(i+=Count;i>=n;) i-=n; return i; }
bool faint(const int* p) { int any=0; for(U i=0;i<Count;++i) any|=p[i]^p[i]>>31; return !any; } // only 0 and -1
bool silent(const void* p) { const U* w=(const U*)p; U any=0; for(U i=0;i<Count;i+=4) any|=w[i]|w[i+1]|w[i+2]|w[i+3]; return !(any<<1); }
void pass(float* x,U line,U i,U n,U fx) {
    for(U done=0;done<Count;) { const U now=least(Count-done,n-i); boRvPass(x+done,(float*)line+i,now,real(fx+0xf8)); done+=now; i=0; }
}
extern "C" __attribute__((used)) U boRvReverb(int* const* bus,U fx) {
    // Another bus mixed in or out, a delay in front of it all, or early echoes (the game's gains are zero).
    if(at(fx+0x10c)|at(fx+0x138)|at(fx+0x13c)|at(fx+0x3c)|((at(fx+0x20)|at(fx+0x24)|at(fx+0x28))<<1)) return 0;
    for(U o=0;o<12;o+=4) if(at(fx+0x68+o)>=at(fx+0x74+o) || at(fx+0xd4+o)>=at(fx+0xe0+o)) return 0;
    if(at(fx+0xb0)>=at(fx+0xb8) || at(fx+0xb4)>=at(fx+0xbc)) return 0;
    U longest=0; for(U o=0;o<12;o+=4) if(at(fx+0x74+o)>longest) longest=at(fx+0x74+o);
    Quiet& q=of(fx);
    alignas(8) U two[4];
    for(U c=0;c<3;++c) {
        float* x=mixed[c]; const U o=4*c;
        const bool none=c==2 && silent(bus[c]);
        if(c==2) {
            if(!none) q.samples[2]=0;
            else if(q.samples[2]>=longest) { if(used) for(U i=0;i<Count;++i) x[i]=0; used=false; continue; }
            used=true;
        }
        boRvFloats(bus[c],x,Count/2,two);
        U i[3]={at(fx+0x68),at(fx+0x6c),at(fx+0x70)};
        for(U done=0;done<Count;) {
            U now=Count-done; for(U j=0;j<3;++j) now=least(now,at(fx+0x74+4*j)-i[j]);
            float* line[3]; for(U j=0;j<3;++j) line[j]=(float*)at(fx+0x44+3*o+4*j)+i[j];
            boRvCombs(x+done,line[0],line[1],line[2],now,real(fx+0x8c),real(fx+0x90),real(fx+0x94));
            done+=now; for(U j=0;j<3;++j) if((i[j]+=now)==at(fx+0x74+4*j)) i[j]=0;
        }
        const bool still=none && silent(x);
        pass(x,at(fx+0x98+2*o),at(fx+0xb0),at(fx+0xb8),fx);
        pass(x,at(fx+0x9c+2*o),at(fx+0xb4),at(fx+0xbc),fx);
        boRvLow(x,&real(fx+0xfc+o),Count,real(fx+0x108));
        pass(x,at(fx+0xc8+o),at(fx+0xd4+o),at(fx+0xe0+o),fx);
        if(c==2) q.samples[2]=still && silent(x) && !(at(fx+0xfc+o)<<1)?q.samples[2]+Count:0;
    }
    float wet,cross; asm("lfs %0,-0x59fc(2)\n\tlfs %1,-0x59f8(2)":"=f"(wet),"=f"(cross));
    boRvMix(mixed[0],mixed[1],mixed[2],bus[0],bus[1],bus[2],Count/2,wet*real(fx+0x134),cross*real(fx+0x12c),real(fx+0x140));
    for(U o=0;o<12;o+=4) {
        at(fx+0xc+o)=after(at(fx+0xc+o),at(fx+0x18)); at(fx+0x68+o)=after(at(fx+0x68+o),at(fx+0x74+o));
        at(fx+0xd4+o)=after(at(fx+0xd4+o),at(fx+0xe0+o));
    }
    at(fx+0xb0)=after(at(fx+0xb0),at(fx+0xb8)); at(fx+0xb4)=after(at(fx+0xb4),at(fx+0xbc));
    return 1;
}
// AX's delay, fn_80203A10: one line per channel, whole numbers.
extern "C" __attribute__((used)) U boRvDelay(int* const* bus,U fx) {
    if(at(fx+0x3c)) return 0;
    for(U o=0;o<12;o+=4) if(at(fx+0xc+o)>=at(fx+0x18+o)) return 0;
    Quiet& q=of(fx);
    for(U c=0;c<3;++c) {
        const U o=4*c,n=at(fx+0x18+o),keep=at(fx+0x24+o),loud=at(fx+0x30+o); U i=at(fx+0xc+o);
        at(fx+0xc+o)=after(i,n);
        U* x=(U*)bus[c];
        const bool none=silent(x);
        if(none && q.samples[c]>=n) continue;   // zero comes out, and is there already
        for(U done=0;done<Count;) {
            const U now=least(Count-done,n-i); done+=now;
            boRvEcho((U*)at(fx+o)+i,x+done-now,now,keep,loud); i=0;
        }
        q.samples[c]=none && keep<=128 && faint((int*)x)?q.samples[c]+Count:0;
    }
    return 1;
}
#define ENTRY(name,fast,frame,back) extern "C" __attribute__((naked,used)) void name() { asm( \
    "stwu 1,-16(1)\n\tmflr 0\n\tstw 0,20(1)\n\tstw 3,8(1)\n\tstw 4,12(1)\n\tbl " #fast "\n\tcmpwi 3,0\n\tlwz 0,20(1)\n\tlwz 3,8(1)\n\t" \
    "lwz 4,12(1)\n\tmtlr 0\n\taddi 1,1,16\n\tbnelr\n\tstwu 1,-" #frame "(1)\n\tlis 12,0x8020\n\tori 12,12," #back "\n\tmtctr 12\n\tbctr"); }
ENTRY(boRvReverbEntry,boRvReverb,0x70,0x2a5c)
ENTRY(boRvDelayEntry,boRvDelay,0x20,0x3a14)
}
void fastReverb(bool on) {
    static bool is; if(on==is) return;
    if(on) {
        if(*(volatile U*)ReverbAt!=ReverbWas || *(volatile U*)DelayAt!=DelayWas) return;
        for(auto& q:quiet) q={}; // the game may have set new effects up since
    }
    hook(ReverbAt,ReverbWas,ReverbStub,on?U(&boRvReverbEntry):0); hook(DelayAt,DelayWas,DelayStub,on?U(&boRvDelayEntry):0);
    is=on;
}
} }
#endif
