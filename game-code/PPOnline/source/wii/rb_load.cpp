// Loads the rollback module for one match: include/wii/rb_api.h.
#ifdef WII_ROLLBACK
#include "wii/rb_api.h"
#include "wii/rb_stats.h"
#include <gf/gf_file_io_handle.h>
#include <gf/gf_heap_manager.h>
#include <gf/gf_memory_pool.h>
#include <memory.h>
extern "C" { void DCFlushRange(const void*,u32); void ICInvalidateRange(const void*,u32); }
namespace wii { extern bool unpackAside;
namespace rb {
const Api* api;
unsigned loadError;
namespace {
using U=unsigned;
unsigned char* block;
unsigned freeIn(Heaps::HeapType id) {
    auto p=(gfMemoryPool*)gfHeapManager::getHeap(id);
    return p?p->getMaxFreeBlockSize():0;
}
// A REL linked by hand, for one that refers only to itself: not on the OS's module list, so the game
// and the rollback's own list of modules never see it.
bool link(unsigned char* m,U size) {
    auto at=[&](U o) -> U& { return *(U*)(m+o); };
    const U sections=at(12),table=at(16),bss=at(32),imports=at(40),importBytes=at(44);
    if(sections>32 || table>size-8*sections || importBytes>64 || imports>size-importBytes) return false;
    U base[32]={};
    for(U i=0;i<sections;++i) {
        U o=at(table+8*i)&~3u,n=at(table+8*i+4);
        if(o?(o>size || n>size-o):(n && n!=bss)) return false;
        base[i]=n?U(o?m+o:m+((size+31)&~31u)):0;
    }
    const U own=at(0);
    for(U k=0;k<importBytes;k+=8) {
        const U from=at(imports+k); U p=at(imports+k+4);
        if(from && from!=own) return false;
        U section=0,where=0;
        for(;;p+=8) {
            if(p>size-8) return false;
            const unsigned char* r=m+p;
            const U type=r[2],target=r[3],add=*(const U*)(r+4);
            where+=*(const unsigned short*)r;
            if(type==203) break;
            if(type==202) { section=target; where=0; if(section>=sections || !base[section]) return false; continue; }
            if(type==201) continue;
            if(!section || (from && (target>=sections || !base[target]))) return false;
            const U a=base[section]+where,v=(from?base[target]:0)+add;
            if(type==1) *(U*)a=v;
            else if(type==4) *(unsigned short*)a=(unsigned short)v;
            else if(type==6) *(unsigned short*)a=(unsigned short)((v+0x8000)>>16);
            else if(type==10) {
                const int d=int(v-a);
                if(d>=0x2000000 || d<-0x2000000) return false;
                *(U*)a=(*(U*)a&0xfc000003u)|(U(d)&0x3fffffcu);
            } else return false;
        }
    }
    return true;
}
}
// For a match without rollback. The PC client plays a frame only when no file and no sound is being read any more
// (GameplaySession.cpp, RunIoWait), so a fighter that changes is there in the same frame on both machines. The module
// does the same for a match with it (rb_replay.cpp, waitForLoads). Songs too: a sudden death builds its stage once the
// music is ready. One that never gets ready is waited for a second, once a match.
// Plain functions: this compiler gives two lambdas of one function the same name, and the linker keeps one.
static inline U wordAt(U a) { return *(const volatile U*)a; }
static U filesLoading() {
    U n=0;
    if(const U manager=wordAt(0x8059fff4)) for(U o=8;o<=12;o+=4) {
        const U q=wordAt(manager+o),u=q?wordAt(q+0x18):0;
        if(u) n+=wordAt(u)&0xffff;
    }
    const U sound=wordAt(0x805a01d0),loader=sound?wordAt(sound+0xb98):0;
    if(loader) { const U a=wordAt(loader+0xcc8),b=wordAt(loader+0xccc); if(a<=0x95 && b<=0x95) n+=a+b; }
    return n;
}
static U songsLoading() { // the archive player is a part of sndSystem, its streams' list at +0x60
    U n=0;
    const U sound=wordAt(0x805a01d0),end=sound+0x18c+0x68;
    if(sound) for(U i=0,node=wordAt(end);i<16 && node>=0x80004000u && node<0x93400000u && !(node&3) && node!=end;++i,node=wordAt(node)) {
        const U f=wordAt(node-0xb8+0x190),error=wordAt(node-0xb8+0x194);
        if(f>>24 && (f>>16&255) && !(f&255) && !(error>>24)) ++n;
    }
    return n;
}
void waitForFiles(bool first) {
    static bool noSong;
    if(first) noSong=false;
    for(U i=0;i<600;++i) {
        if(!filesLoading() && (noSong || !songsLoading())) return;
        if(i>=60 && !filesLoading()) { noSong=true; return; }
        if(const U manager=wordAt(0x8059fff4)) ((void(*)(U))0x80022f84)(manager); // hands requests on, retires finished ones
        if(!filesLoading() && (noSong || !songsLoading())) return;
        ((void(*)())0x801e892c)();                                                // VIWaitForRetrace
    }
}
bool banned;
static void loadModule();
void readSwitch() {
    gfFileIOHandle file;
    file.read("plugins/bo-norb.bin",Heaps::MenuInstance,0);
    if(void* p=file.getBuffer()) { banned=true; free(p); }
    file.release();
#ifdef WII_PLAYER
    // Four fighters leave no block big enough for the file, and a session may begin with them. The menu's heap has it.
    if(!banned) loadModule();
#endif
}
#ifdef WII_RB_TEST
bool freeModule; // tests: the old way, the module freed with the match
#endif
static const Api* loaded;
static unsigned taken;
unsigned moduleBytes() { return taken; }
// The module, once a session, into the Sound heap: 0.7 MB of it are free from the boot menu on, nothing moves it, and
// it is not in the rolled back state. The whole file for a moment in a heap that has the room.
static void loadModule() {
    if(loaded) return;
    gfFileIOHandle file;
    // On a menu there are no fighters' heaps, with four fighters the fourth one's is in use: then the one of these with
    // the most room (the file is about 0.9 MB).
    Heaps::HeapType at=Heaps::Fighter4Resource;
    if(freeIn(at)<0x100000) {
        const Heaps::HeapType some[]={Heaps::MenuInstance,Heaps::FighterTechqniq,Heaps::Fighter1Resource,Heaps::Fighter2Resource,Heaps::Fighter3Resource,Heaps::Network};
        for(auto h:some) if(freeIn(h)>freeIn(at)) at=h;
    }
    file.read("plugins/PPOnline.rel",at,0);
    auto data=(unsigned char*)file.getBuffer();
    const U size=data?U(file.getSize()):0;
    auto word=[&](U o) { return *(const U*)(data+o); };
    // [loader][blocks][this module]["PPRB",offset,size,version][plugin]["PPOL",offset,size,1]
    U tag=0;
    if(size>=48 && word(size-16)==0x50504f4c) tag=word(size-12);
    if(tag>=32 && !(tag&15) && tag<size && word(tag-16)==0x50505242 && word(tag-4)==Api::Version) {
        const U from=word(tag-12),n=word(tag-8);
        if(!(from&31) && from<tag && n>=76 && n<=tag-16-from) {
            const U bss=word(from+32),bytes=((n+31)&~31u)+bss;
            loadError=302;
            if(bss<0x10000 && freeIn(Heaps::Sound)>bytes+0x20000) block=(unsigned char*)gfHeapManager::alloc(Heaps::Sound,bytes);
            if(block) {
                loadError=303;
                memcpy(block,data+from,n);
                memset(block+n,0,bytes-n);
                if(link(block,n)) {
                    DCFlushRange(block,bytes); ICInvalidateRange(block,bytes);
                    const U o=*(U*)(block+52),section=block[48];
                    const U code=U(block)+(*(U*)(block+*(U*)(block+16)+8*section)&~3u)+o;
                    loaded=((const Api*(*)())code)();
                    if(loaded->version!=Api::Version) loaded=nullptr;
                }
                if(loaded) taken=bytes;
                else { free(block); block=nullptr; } // nothing of it ever ran in a hook
            }
        } else loadError=304;
    } else loadError=size?304:305;
    if(data) free(data);
    file.release();
}
bool load(unsigned players) {
    if(api) { api->setPlayers(players); return true; }     // as before: already loaded for this match
    loadError=banned?306:0;
    if(banned) return false;
    if(match.force==99 || (players<4 && freeIn(Heaps::Fighter4Resource)<(players>2?0x550000u:0x100000u)) || (players<3 && freeIn(Heaps::Fighter3Resource)<0x550000)) { loadError=301; return false; }
    if(!loaded) loadModule();
    if(!loaded) return false;
    loadError=0;
    if(!loaded->setPlayers(players)) { loadError=307; return false; }
    api=loaded;
    unpackAside=true;
    return true;
}
void unload() {
    unpackAside=false;
    api=nullptr;
#ifdef WII_RB_TEST
    if(freeModule && block) { memset(block,0,0x6000); free(block); block=nullptr; loaded=nullptr; }
#endif
}
} }
#endif
