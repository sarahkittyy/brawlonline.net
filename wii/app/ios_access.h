#pragma once
/* Two in-memory patches of the running IOS, for software that Homebrew Channel (or our channel's own TMD) already
 * gave full hardware access. Nothing is written to the Wii's NAND, and both are gone after the next IOS start.
 * Shared by the launcher (C++) and the channel's forwarder (C). */
#include <gctypes.h>
#include <string.h>
#include <ogc/cache.h>
static inline int iosAccess(void) { return *(volatile u32*)0xCD800064==0xFFFFFFFFu; }
/* The big-endian word at `at`'s aligned address, with the byte at `at` replaced. */
static inline u32 iosWordWith(u32 word,u32 at,u8 value) {
    const unsigned shift=8*(3-(at&3u));
    return (word&~((u32)0xFF<<shift))|((u32)value<<shift);
}
/* Write `value` at `offset` from every match of `pattern`; returns how many. Host tests call this on IOS modules. */
static inline int iosPatchRangeVia(u8 *from,u8 *to,const u8 *pattern,unsigned length,unsigned offset,u8 value,int uncached) {
    int found=0;
    u8 *p;
    for(p=from;p+offset<to && p+length<=to;p+=2) {
        if(*p!=*pattern || memcmp(p,pattern,length)) continue;
        if(uncached) {
            /* On a Wii: through the uncached mirror (0x93... -> 0xD3...), so that no whole cache line goes back over what
             * IOS changed since (v51). Always as an aligned 32-bit word: the memory controller repeats a smaller uncached
             * write over the word, so v51's one byte wiped the instruction and the title's signature was still refused. */
            const u32 at=(u32)(p+offset);
            volatile u32 *w=(volatile u32*)((at&~3u)|0x40000000u);
            const u32 word=iosWordWith(*w,at,value);
            *w=word;
            if(*w!=word) continue;   /* still protected: not patched */
        } else {
            p[offset]=value;
            DCFlushRange((void*)((u32)(p+offset)&~31u),32);
        }
        ++found;
    }
    return found;
}
static inline int iosPatchRange(u8 *from,u8 *to,const u8 *pattern,unsigned length,unsigned offset,u8 value) {
    return iosPatchRangeVia(from,to,pattern,length,offset,value,0);
}
/* Where IOS's own memory begins: right after the buffers it shares with us, whose end is at 0x80003134. Everything
 * below is ours: with IOS 58 that is up to 0x93600000, and the USB and Bluetooth heaps are in its last 256 KB.
 * Up to v49 all of it from 0x93400000 was invalidated here: what those heaps had only in the cache was lost, and the
 * next packet of a Wii Remote stopped a real Wii ("Exception (DSI)", v48). So: start at IOS, and flush, never invalidate. */
static inline u8 *iosStart(u32 shared) { return (u8*)(shared>=0x93400000u && shared<0x93800000u ? shared : 0x93600000u); }
static inline int iosPatch(const u8 *pattern,unsigned length,unsigned offset,u8 value) {
    if(!iosAccess()) return -1;
    u8 *from=iosStart(*(volatile u32*)0x80003134);
    *(volatile u16*)0xCD8B420A=0;   /* MEM2 protection off: IOS lives at the top of MEM2 */
    DCFlushRange(from,(u32)(0x94000000-(u32)from));
    return iosPatchRangeVia(from,(u8*)0x94000000,pattern,length,offset,value,1);
}
/* ES gives the program hardware access again after an IOS reload instead of taking it away. */
static const u8 esAccessPattern[]={0x68,0x5B,0x22,0xEC,0x00,0x52,0x18,0x9B,0x68,0x1B,0x46,0x98,0x07,0xDB};
static inline int iosKeepAccess(void) { return iosPatch(esAccessPattern,sizeof esAccessPattern,25,0x01); }
/* The signature comparison, as homebrew title installers patch it (older and newer IOS builds). */
static const u8 signOldPattern[]={0x20,0x07,0x23,0xA2},signNewPattern[]={0x20,0x07,0x4B,0x0B};
static inline int iosAllowHomebrewTitles(void) {
    int a=iosPatch(signOldPattern,4,1,0x00);
    if(a<0) return a;
    return a+iosPatch(signNewPattern,4,1,0x00);
}
