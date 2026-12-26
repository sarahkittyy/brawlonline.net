// Time-base ticks of chat's cryptography on an emulated Broadway (chat_timing.py runs it).
// The bytes are checked too, so a miscompiled PowerPC build cannot pass.
#include "wii/chat_crypto.h"
#include "../source/wii/chat_crypto.cpp"
using namespace wii::chatcrypto;
extern "C" void* memcpy(void* d,const void* s,unsigned n) { auto a=(volatile unsigned char*)d; auto b=(const unsigned char*)s; while(n--) *a++=*b++; return d; }
extern "C" void* memset(void* d,int c,unsigned n) { auto a=(volatile unsigned char*)d; while(n--) *a++=(unsigned char)c; return d; }
static unsigned tick() { unsigned t; asm volatile("mftb %0":"=r"(t)::"memory"); return t; }
extern "C" __attribute__((used)) void run() {
    auto out=(volatile unsigned*)0x80080000;
    auto stack=(volatile unsigned*)0x80060000;                        // painted, to see how deep the calls go
    static const char g[]="room-KFQB-12",from[]="11111111-1111-4111-8111-111111111111",to[]="22222222-2222-4222-8222-222222222222";
    static byte seedA[32],ka[32],kb[32],pubA[32],xa[32],xb[32],key[32],key2[32],sig[64],msig[64],nonce[24],box[MaxBox];
    static Opened o; static char text[300];
    out[0]=1;
    for(unsigned i=0;i<32;++i) { seedA[i]=byte(i); ka[i]=byte(0x40+i); kb[i]=byte(0x60+i); }
    for(unsigned i=0;i<24;++i) nonce[i]=byte(0x80+i);
    for(unsigned i=0;i<300;++i) text[i]=char('a'+i%26);
    unsigned sp; asm volatile("mr %0,1":"=r"(sp));
    const unsigned words=(sp-32-0x80060000)/4;
    for(unsigned i=0;i<words;++i) stack[i]=0xa5a5a5a5;
    unsigned k=1,t; bool good=true;
    #define STEP(x) t=tick(); x; out[k++]=tick()-t;
    STEP(identityPublic(pubA,seedA))
    STEP(groupPublic(xa,ka))
    groupPublic(xb,kb);
    STEP(signGroupKey(sig,seedA,pubA,g,xa))
    STEP(good&=verifyGroupKey(pubA,sig,g,xa))
    STEP(good&=pairKey(key,ka,xa,xb,g))
    good&=pairKey(key2,kb,xb,xa,g) && equal(key,key2,32);
    STEP(signMessage(msig,seedA,pubA,g,from,1,text,300))
    unsigned n=0;
    STEP(n=seal(box,key,nonce,g,from,to,1,msig,text,300))
    STEP(good&=open(o,key2,g,from,to,box,n)==Open::Ok)
    STEP(good&=verifyMessage(pubA,o.sig,g,from,o.seq,o.text,o.n))
    for(unsigned i=0;i<300;++i) good&=o.text[i]==text[i];
    unsigned deep=0; while(deep<words && stack[deep]==0xa5a5a5a5) ++deep;
    out[k++]=sp-(0x80060000+4*deep);
    for(unsigned i=0;i<8;++i) out[k++]=((unsigned*)key)[i];
    for(unsigned i=0;i<8;++i) out[k++]=((unsigned*)pubA)[i];
    out[k++]=good; out[k++]=*(volatile unsigned*)0x800000f8;
    out[0]=10;
}
extern "C" __attribute__((naked)) void _start() { asm volatile("lis 1,0x8007\n\tsubi 1,1,0x1000\n\tbl run\n\t1: b 1b\n\tmtspr 1011,3"); }
