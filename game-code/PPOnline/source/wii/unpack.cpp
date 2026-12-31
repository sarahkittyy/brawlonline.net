// Where Brawl puts a compressed file while it unpacks it.
//
// gfArchive's reader (text+0x15CA4) moves every compressed costume out of the way before it
// unpacks it: a block of the file's size from the Network heap (archive+0x18), a copy, the
// unpacking, the block freed again, all in one call. On a PC the Network heap is empty then. On
// a Wii this plugin lives in it, and 78 of Project+ 3.2.1's 854 costumes (Sheik's first one,
// 975,092 bytes; the biggest 1,096,170) no longer fit: the copy went to address 0 and the game
// stopped with a data exception on the loading screen, for either player's character.
//
// The block only has to exist during that one call, so it may come from any heap with room. An
// empty heap first: nothing else is placed in it meanwhile, so it is empty again afterwards.
#ifdef WII_PLAYER
#include <gf/gf_heap_manager.h>
#include <gf/gf_memory_pool.h>
#include <OS/OSError.h>
#include "online.h"
#include <sy_core.h>
#include "wii/unpack_lz.h"
#include <memory.h>

namespace wii {
bool unpackAside; // rb_load.cpp: rollback has taken those heaps
bool unpackFour;  // staging.cpp: a match of the mesh session, where every fighter's heap may be in use
typedef void* (*PoolAlloc)(gfMemoryPool*,unsigned,int);
static gfMemoryPool* roomFor(gfMemoryPool* network,unsigned size) {
    const unsigned need=size+64;
    if(network && network->getMaxFreeBlockSize()>=need) return network;
    gfMemoryPool* best=network;
    unsigned room=0;
    // With rollback on, the third and fourth fighters' heaps hold its snapshots; the fourth's has this
    // much left free for us. Never a fighter's own heap then: it needs the room for the unpacked file.
    gfMemoryPool* fourth=g_HeapInfos[Heaps::Fighter4Resource].m_memoryPool;
    const bool snapshots=__atomic_load_n(&unpackAside,__ATOMIC_RELAXED);
    if(snapshots && fourth && fourth->getMaxFreeBlockSize()>=need) return fourth;
    // With 3 or 4 fighters none of their heaps is idle. The heap of the fighters' techniques (1,153 KB) holds next to nothing
    // while a match loads and at most 126 KB in one, so it has room for the biggest costume file (1,096,170 bytes) at
    // the loading and for Sheik's and Zelda's (975,092) at any time (heap watch, 2026-12-20; 4 fighters not measured yet).
    const bool four=__atomic_load_n(&unpackFour,__ATOMIC_RELAXED);
    gfMemoryPool* spare=g_HeapInfos[Heaps::FighterTechqniq].m_memoryPool;
    if(four && spare && spare->getMaxFreeBlockSize()>=need) return spare;
    // Then any other heap but a fighter's own, which needs its room for the unpacked file; those only if nothing else has it.
    for(unsigned pass=four?0:1;pass<2 && best==network;++pass) for(unsigned i=0;i<0x47;++i) {
        if(!pass && i>=Heaps::Fighter1Resource && i<=Heaps::Fighter4Resource2) continue;
        gfMemoryPool* pool=g_HeapInfos[i].m_memoryPool;
        const unsigned a=unsigned(pool), total=g_HeapInfos[i].m_size;
        if(!pool || pool==network || (a&31) || total<need ||
           !((a>=0x80400000 && a<0x81800000) || (a>=0x90000000 && a<0x93600000))) continue;
        const unsigned free=pool->getMaxFreeBlockSize();
        if(free<need) continue;
        // Nothing allocated (the pool's own header aside) beats any amount of room.
        const unsigned score=free+256>=total ? 0x80000000u+(0x7fffffffu-free) : free;
        if(score>room) { room=score; best=pool; }
    }
    return best;
}
extern "C" void* boUnpackBlock(gfMemoryPool* network,unsigned size,int align) {
    gfMemoryPool* pool=roomFor(network,size);
#ifdef WII_LOCAL
    if(pool!=network) OSReport("[BO-Local] unpack %u bytes in pool %08x\n",size,unsigned(pool));
#endif
    return ((PoolAlloc)0x80025c58)(pool,size,align);
}
static bool fits(gfMemoryPool* pool,unsigned size) { return pool && pool->getMaxFreeBlockSize()>=size+64; }
#ifdef WII_LOCAL
extern "C" { unsigned boUnpackSplit,boUnpackLargest; }    // the bench: how often in pieces; the largest piece to be used (0: no limit)
static unsigned splitLimit() { return boUnpackLargest?boUnpackLargest:~0u; }
#else
static unsigned splitLimit() { return ~0u; }
#endif
// The game's steps from 0x80015CB0 to 0x80015D08 in one. Null: they have to be the game's own (one piece fits, or nothing can be done).
extern "C" unsigned char* boUnpackWhole(unsigned char* file,unsigned size,unsigned full,gfMemoryPool* home,gfMemoryPool* network) {
    if(!__atomic_load_n(&unpackFour,__ATOMIC_RELAXED)) return nullptr;
    gfMemoryPool* best=roomFor(network,size);
    if(splitLimit()==~0u && best!=home && fits(best,size)) return nullptr;
    static Pieces s;                          // one file at a time: the game's archive reader
    s.count=0;
    // The fighter's own heap is left alone: it has to take the unpacked file.
    unsigned done=0;
    for(unsigned pass=0;done<size && s.count<Pieces::Most;++pass) {
        gfMemoryPool* pool=nullptr; unsigned room=0;
        for(unsigned i=0;i<0x47;++i) {
            gfMemoryPool* q=g_HeapInfos[i].m_memoryPool; const unsigned a=unsigned(q);
            if(!q || q==home || (a&31) || i==Heaps::Sound || !((a>=0x80400000 && a<0x81800000) || (a>=0x90000000 && a<0x93600000))) continue;
            const unsigned free=q->getMaxFreeBlockSize();
            if(free>room) { room=free; pool=q; }
        }
        if(!pool || room<0x8000) break;       // many small crumbs would take what the game needs itself
        unsigned n=(room-0x1000)&~31u;
        if(n>splitLimit()) n=splitLimit()&~31u;
        if(n>size-done) n=size-done;
        auto* at=(unsigned char*)((PoolAlloc)0x80025c58)(pool,n,32);
        if(!at) break;
        memcpy(at,file+done,n);
        s.part[s.count].at=at; s.part[s.count++].n=n;
        done+=n;
    }
    unsigned char* out=nullptr;
    if(done==size) {
        free(file);
        out=(unsigned char*)((PoolAlloc)0x80025c58)(home,full,32);
        if(out && !lz(s,out,full)) OSReport("[BO-Wii] a packed file is broken\n");
        if(out) ((void(*)(void*,unsigned))0x801d76e8)(out,full);      // DCFlushRange, as the game
#ifdef WII_LOCAL
        ++boUnpackSplit;
        OSReport("[BO-Local] unpack %u bytes in %u pieces, the first %u\n",size,s.count,s.part[0].n);
#endif
    }
    while(s.count) free((void*)s.part[--s.count].at);
    return out;
}
// In place of `lwz r3,0x18(r19)` (0x80015CB0): r24 the file, r21 its size, r22 the unpacked size, r18 its heap, r19 the archive.
__attribute__((naked)) static void wholeHook() {
    asm volatile(
        "mr 3,24\n\t"
        "mr 4,21\n\t"
        "mr 5,22\n\t"
        "mr 6,18\n\t"
        "lwz 7,0x18(19)\n\t"
        "bl boUnpackWhole\n\t"
        "cmpwi 3,0\n\t"
        "lis 12,0x8001\n\t"
        "beq 1f\n\t"
        "mr 24,3\n\t"
        "ori 12,12,0x5d0c\n\t"
        "mtctr 12\n\t"
        "bctr\n\t"
        "1: lwz 3,0x18(19)\n\t"
        "ori 12,12,0x5cb4\n\t"
        "mtctr 12\n\t"
        "bctr\n\t");
}
// In place of the allocation's `bl` (0x80015CBC). The volatile registers are the call's.
__attribute__((naked)) static void unpackHook() {
    asm volatile(
        "bl boUnpackBlock\n\t"
        "lis 12,0x8001\n\t"
        "ori 12,12,0x5cc0\n\t"
        "mtctr 12\n\t"
        "bctr\n\t");
}
void installUnpack(CoreApi* api) {
    if(*(volatile unsigned*)0x80015cbc==0x4800ff9d)
        api->sySimpleHook(0x80015cbc,reinterpret_cast<void*>(unpackHook));
    else OSReport("[BO-Wii] unpack hook mismatch\n");
    if(*(volatile unsigned*)0x80015cb0==0x80730018) api->sySimpleHook(0x80015cb0,reinterpret_cast<void*>(wholeHook));
}
}
#endif
