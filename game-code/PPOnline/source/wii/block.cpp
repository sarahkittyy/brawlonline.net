// The loader of the plugin's code blocks: include/wii/block.h.
#ifdef WII_PLAYER
#include "wii/block.h"
#include <gf/gf_file_io_handle.h>
#include <gf/gf_heap_manager.h>
#include <gf/gf_memory_pool.h>
#include <OS/OSCache.h>
#include <OS/OSThread.h>
#include <memory.h>
namespace wii { namespace rb { unsigned moduleBytes(); } namespace block {        // rb_load.cpp
namespace {
using U=unsigned; using B=unsigned char;
enum : U { MaxSections=128 };                 // the compiler gives many a constant its own: rooms has 71. reltool.py holds a build to it
struct Entry { U tag,offset,size,crc; };
// Found by its first two words and filled in by reltool.py pack. volatile: the compiler must not read it now.
struct Table { U magic[2],fileSize; Entry entry[MaxBlocks]; };
volatile Table table __attribute__((used))={{0x42574c4b,0x54424c31},0,{}};
U crc(const B* p,U n) {                       // CRC-32, as zlib's
    U t[16],c=~0u;
    for(U i=0;i<16;++i) { U v=i; for(U j=0;j<4;++j) v=v>>1^(v&1?0xedb88320u:0); t[i]=v; }
    while(n--) { c^=*p++; c=c>>4^t[c&15]; c=c>>4^t[c&15]; }
    return ~c;
}
// A REL linked by hand, for one that refers only to itself and to the game's own program: it is not on the OS's
// module list, so neither the game nor the rollback's list of modules sees it. Relocations are read from the
// file's copy `f` and never kept. Every offset is bounded: a damaged block is refused, not followed.
bool place(const B* f,U size,U& image,U& bytes) {
    auto at=[&](U o) { return *(const U*)(f+o); };
    if(size<8*MaxSections+76 || at(12)>MaxSections || at(16)>size-8*at(12) || (at(16)&3)) return false;
    image=0;
    for(U i=0;i<at(12);++i) {
        const U o=at(at(16)+8*i)&~3u,n=at(at(16)+8*i+4);
        if(o && (o>size || n>size-o)) return false;
        if(o && n && o+n>image) image=o+n;
        if(!o && n && n!=at(32)) return false;
    }
    if(at(32)>0x40000) return false;
    image=(image+31)&~31u;
    if(image>((size+31)&~31u)) return false;
    bytes=image+((at(32)+31)&~31u);
    return true;
}
bool link(const B* f,U size,B* m,U image) {
    auto at=[&](U o) { return *(const U*)(f+o); };
    const U sections=at(12),importBytes=at(44),own=at(0);
    if(importBytes>64 || at(40)>size-importBytes) return false;
    U base[MaxSections]={},length[MaxSections]={};
    for(U i=0;i<sections;++i) {
        const U o=at(at(16)+8*i)&~3u,n=at(at(16)+8*i+4);
        if(n) { base[i]=U(o?m+o:m+image); length[i]=n; }
    }
    for(U k=0;k<importBytes;k+=8) {
        const U from=at(at(40)+k);
        U p=at(at(40)+k+4),section=0,where=0;
        if((from && from!=own) || (p&3)) return false;
        for(;;p+=8) {
            if(p>size-8) return false;
            const B* r=f+p;
            const U type=r[2],target=r[3],add=*(const U*)(r+4);
            where+=*(const unsigned short*)r;
            if(type==203) break;
            if(type==202) { section=target; where=0; if(section>=sections || !base[section]) return false; continue; }
            if(type==201) continue;
            const U wide=type==1 || type==10?4:2;
            if(!section || length[section]<wide || where>length[section]-wide || (from && (target>=sections || !base[target]))) return false;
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
U startOf(const B* f,U size,B* m) {           // _prolog
    const U s=f[48],o=*(const U*)(f+52);
    if(s>=*(const U*)(f+12)) return 0;
    const U at=*(const U*)(f+*(const U*)(f+16)+8*s)&~3u,n=*(const U*)(f+*(const U*)(f+16)+8*s+4);
    return at && n>=4 && o<=n-4 ? U(m)+at+o : 0;
}
}
U freeIn(int heap) {
    auto p=(gfMemoryPool*)gfHeapManager::getHeap((Heaps::HeapType)heap);
    return p?p->getMaxFreeBlockSize():0;
}
void open(File& file,int heap) {
    file.data=nullptr; file.error=NotPacked;
    const U size=table.fileSize;
    if(!size) return;
    // The menu's own heap, else a fighter's, whichever has the room (a read without it is the game's to handle).
    static const unsigned char temp[]={42,18,19,20,21};
    int from=0;
    if(heap) { if(freeIn(heap)>size+0x10000) from=heap; }
    else for(U i=0;!from && i<sizeof temp;++i) if(freeIn(temp[i])>size+0x10000) from=temp[i];
    file.error=NoRoomToRead;
    if(!from) return;
    gfFileIOHandle h;
#ifdef WII_PREVIEW
    h.read("plugfix/PPOnline.rel",(Heaps::HeapType)from,0);
#else
    h.read("plugins/PPOnline.rel",(Heaps::HeapType)from,0);
#endif
    file.data=(B*)h.getBuffer();
    file.error=file.data && U(h.getSize())==size?Ok:NotRead;
    h.release();
}
void close(File& file) { if(file.data) free(file.data); file.data=nullptr; file.error=NotRead; }
bool load(Code& code,const File& file,U tag,const Home* homes,U homeN,U extra,const void* host) {
    if(code.api) return true;
    code.base=code.extra=nullptr; code.bytes=0;
    code.error=file.error;
    if(code.error) return false;
    U offset=0,size=0,want=0;
    for(U i=0;i<MaxBlocks;++i) if(table.entry[i].tag==tag) { offset=table.entry[i].offset; size=table.entry[i].size; want=table.entry[i].crc; }
    const U total=table.fileSize;
    if(!size || (offset&31) || (size&31) || offset>total || size>total-offset) { code.error=NotPacked; return false; }
    const B* f=file.data+offset;
    U image,bytes;
    if(crc(f,size)!=want) code.error=Damaged;
    else if(!place(f,size,image,bytes)) code.error=BadShape;
    else {
        extra=(extra+31)&~31u;
        code.error=NoRoom;
        B* m=nullptr;
        for(U i=0;!m && i<homeN;++i)
            if(freeIn(homes[i].heap)+rb::moduleBytes()>=bytes+extra+64+homes[i].keep) m=(B*)gfHeapManager::alloc((Heaps::HeapType)homes[i].heap,bytes+extra);
        if(m) {
            memcpy(m,f,image);
            memset(m+image,0,bytes+extra-image);
            const U start=startOf(f,size,m);
            code.error=BadLink;
            if(start && link(f,size,m,image)) {
                DCFlushRange(m,bytes); ICInvalidateRange(m,bytes);
                code.base=m; code.extra=extra?m+bytes:nullptr; code.bytes=bytes+extra;
                code.api=((const void*(*)(const void*,B*))start)(host,code.extra);
                code.error=code.api?Ok:Refused;
            }
            if(!code.api) { free(m); code.base=code.extra=nullptr; code.bytes=0; }
        }
    }
    return code.api!=nullptr;
}
} }
#endif
