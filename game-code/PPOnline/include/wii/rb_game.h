#pragma once
// The game's functions and memory for the rollback module. It runs from MEM2, out of reach of a relative
// branch to the game, so everything is called by address (symbol names: BrawlHeaders/RSBE01.lst).
extern "C" { void* memcpy(void*,const void*,unsigned long); void* memset(void*,int,unsigned long); }
namespace wii { namespace rb {
inline void DCFlushRange(const void* p,unsigned n) { ((void(*)(const void*,unsigned))0x801d76e8)(p,n); }
inline void ICInvalidateRange(const void* p,unsigned n) { ((void(*)(const void*,unsigned))0x801d77cc)(p,n); }
inline void* heapPool(unsigned id) { return *(void* const volatile*)(0x80494958u+16*id+4); }
inline unsigned largestFree(unsigned id) { void* p=heapPool(id); return p?((unsigned(*)(void*))0x8002606c)(p):0; }
inline void* takeBlock(unsigned id,unsigned n) { return ((void*(*)(unsigned,unsigned))0x800249e4)(id,n); }
inline void giveBlock(void* p) { ((void(*)(void*))0x8002632c)(p); }
// MEM1; MEM2 up to the end of the last heap in the game's own table; and the one range P+ keeps above it.
extern unsigned heapsEnd;
inline bool within(unsigned a,unsigned n,unsigned lo,unsigned hi) { return a>=lo && a<=hi && n<=hi-a; }
inline bool gameMemory(unsigned a,unsigned n) {
    return within(a,n,0x80000000u,0x81800000u) || within(a,n,0x90000000u,heapsEnd) ||
           within(a,n,0x935f0000u,0x935f2200u);
}
extern void (*atRender)(); // called when a new frame starts to draw
} }
